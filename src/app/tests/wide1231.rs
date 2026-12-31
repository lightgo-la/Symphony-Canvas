//! 12-31, "also good to have": notes picked along with cards, cells pasted as a table, a
//! filter by several values, the header row kept in sight, the run history searched, a
//! canvas with its files, and an assistant that reads and writes memos and tables.
use super::canvas_tables::{click_named, drag, right_click, tap};
use super::*;
use crate::assist::{Sent, Turn, read_reply};
use egui::{Key, Modifiers, Pos2};

struct Desk {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

impl Desk {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        no_network(&mut app);
        app.switch_provider(crate::store::Provider::Mock);
        app.nodes.clear();
        app.config.assist.button = false;
        app.canvas = [290.0, 0.0];
        let mut d = Self { app, frame, ctx };
        d.idle();
        d
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn card(&mut self, title: &str, pos: [f32; 2]) -> usize {
        self.app.add_node(title.into(), "할 일".into(), true);
        let n = self.app.nodes.last_mut().unwrap();
        n.pos = pos;
        let id = n.id;
        self.app.selected.clear();
        id
    }

    fn memo(&mut self, text: &str, pos: [f32; 2]) -> usize {
        let id = self.app.add_note(Some(pos));
        self.app.notes.last_mut().unwrap().text = text.into();
        self.app.note_focus = None;
        self.idle();
        id
    }

    fn table(&mut self, rows: &[&[&str]], pos: [f32; 2]) -> usize {
        let rows = rows
            .iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect());
        let id = self
            .app
            .add_table_from_rows(rows.collect(), Some(pos), "표")
            .unwrap();
        self.app.note_cell = None;
        self.idle();
        id
    }

    fn note(&self, id: usize) -> &crate::node::CanvasNote {
        self.app.notes.iter().find(|n| n.id == id).unwrap()
    }

    fn head(&self, id: usize) -> Pos2 {
        self.app.note_on_screen(self.note(id)).1.min + egui::vec2(20.0, 6.0)
    }

    fn on_card(&self, id: usize) -> Pos2 {
        let n = self.app.nodes.iter().find(|n| n.id == id).unwrap();
        let r = n.last_rect.unwrap();
        // Between the title and the bar's buttons.
        Pos2::new(r[2] - 40.0, r[1] + 16.0)
    }

    fn click(&mut self, at: Pos2, shift: bool) {
        let held = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let events = [
            vec![egui::Event::PointerMoved(at)],
            vec![left_button(at, true)],
            vec![left_button(at, false)],
            vec![],
        ];
        for events in events {
            let mut raw = frame_input(screen_rect(), events);
            raw.events.insert(0, egui::Event::ModifiersChanged(held));
            run_frame_with(&mut self.app, &mut self.frame, &self.ctx, raw);
        }
        let mut raw = frame_input(screen_rect(), vec![]);
        raw.events
            .insert(0, egui::Event::ModifiersChanged(Modifiers::NONE));
        run_frame_with(&mut self.app, &mut self.frame, &self.ctx, raw);
        self.idle();
    }

    fn drag(&mut self, from: Pos2, by: egui::Vec2) {
        drag(&mut self.app, &mut self.frame, &self.ctx, from, from + by);
        self.idle();
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        tap(&mut self.app, &mut self.frame, &self.ctx, key, mods);
    }

    fn press(&mut self, name: &str) {
        click_named(&mut self.app, &mut self.frame, &self.ctx, name);
    }

    /// Opens a menu inside a menu: it follows the pointer.
    fn hover(&mut self, name: &str) {
        let at = any_widget(&mut self.app, &mut self.frame, &self.ctx, |n| {
            n.label() == Some(name)
        });
        let at = at.unwrap_or_else(|| {
            let all: Vec<String> = self.painted().into_iter().map(|(t, _)| t).collect();
            panic!("no menu {name}: {all:?}")
        });
        for _ in 0..3 {
            let over = vec![egui::Event::PointerMoved(at)];
            run_frame(&mut self.app, &mut self.frame, &self.ctx, over);
        }
    }

    fn has(&mut self, name: &str) -> bool {
        any_widget(&mut self.app, &mut self.frame, &self.ctx, |n| {
            n.label() == Some(name)
        })
        .is_some()
    }

    /// What the texts painted this frame say, and where.
    fn painted(&mut self) -> Vec<(String, egui::Rect)> {
        let input = frame_input(screen_rect(), vec![]);
        let out = crate::theme::test_pass(&self.ctx, input, |ctx| {
            App::update(&mut self.app, ctx, &mut self.frame);
        });
        let texts = out.shapes.into_iter().filter_map(|c| match c.shape {
            egui::Shape::Text(s) => {
                let at = s.galley.rect.translate(s.pos.to_vec2());
                c.clip_rect
                    .intersects(at)
                    .then(|| (s.galley.text().to_string(), at.intersect(c.clip_rect)))
            }
            _ => None,
        });
        texts.collect()
    }

    fn place(&self, card: usize) -> [f32; 2] {
        self.app.nodes.iter().find(|n| n.id == card).unwrap().pos
    }
}

fn moved(from: [f32; 2], to: [f32; 2], by: [f32; 2]) -> bool {
    (0..2).all(|i| (to[i] - from[i] - by[i]).abs() < 0.6)
}

/// Shift+click puts a memo in with a card, a click elsewhere lets both go; a drag of either
/// moves both, and Delete pressed twice takes both out in one undo step.
#[test]
fn a_card_and_a_memo_are_moved_and_deleted_as_one() {
    let mut d = Desk::new();
    let card = d.card("표지", [420.0, 40.0]);
    let memo = d.memo("같이 갈 글", [20.0, 60.0]);
    let other = d.memo("남을 글", [20.0, 320.0]);
    d.idle();
    d.click(d.on_card(card), false);
    assert_eq!(d.app.selected, [card].into());
    d.click(d.head(memo), true);
    assert_eq!(d.app.notes_picked(), [memo]);
    assert!(d.app.selected.contains(&card), "the card is let go");
    // Out of it, and in again.
    d.click(d.head(memo), true);
    assert!(d.app.notes_picked().is_empty());
    d.click(d.head(memo), true);

    let (a, b, c) = (d.place(card), d.note(memo).pos, d.note(other).pos);
    let by = egui::vec2(50.0, 30.0);
    d.drag(d.head(memo), by);
    let z = d.app.zoom;
    let step = [by.x / z, by.y / z];
    assert!(moved(a, d.place(card), step), "{a:?} {:?}", d.place(card));
    assert!(moved(b, d.note(memo).pos, step));
    assert_eq!(d.note(other).pos, c);
    assert_eq!(d.app.notes_picked(), [memo], "the drag let it go");
    d.drag(d.on_card(card), -by);
    assert!(moved(a, d.place(card), [0.0, 0.0]), "{:?}", d.place(card));
    assert!(
        moved(b, d.note(memo).pos, [0.0, 0.0]),
        "{:?}",
        d.note(memo).pos
    );
    d.app.undo();
    assert!(moved(b, d.note(memo).pos, step), "one step for both");
    assert!(moved(a, d.place(card), step));
    d.app.redo();
    d.idle();

    d.app.selected = [card].into();
    d.app.pick_notes([memo]);
    d.idle();
    let before = (d.app.nodes.len(), d.app.notes.clone());
    d.key(Key::Delete, Modifiers::NONE);
    assert_eq!((d.app.nodes.len(), d.app.notes.len()), (1, 2), "one press");
    d.key(Key::Delete, Modifiers::NONE);
    assert!(d.app.nodes.is_empty());
    assert_eq!(d.app.notes.len(), 1);
    assert_eq!(d.app.notes[0].id, other);
    d.app.undo();
    assert_eq!((d.app.nodes.len(), d.app.notes.clone()), before);

    // A click on another card picks that alone.
    d.app.selected = [card].into();
    d.app.pick_notes([memo]);
    let far = d.card("다른 카드", [420.0, 380.0]);
    d.app.selected = [card].into();
    d.app.pick_notes([memo]);
    d.idle();
    d.click(d.on_card(far), false);
    assert!(d.app.notes_picked().is_empty());
    assert_eq!(d.app.selected, [far].into());
}

/// Copied together, they come back together: the card's link goes to the new memo, not to
/// the old one, and everything picked is what was pasted.
#[test]
fn cards_and_notes_are_pasted_with_their_links() {
    let mut d = Desk::new();
    let card = d.card("요약", [420.0, 40.0]);
    let table = d.table(&[&["품목", "값"], &["사과", "3"]], [20.0, 60.0]);
    let memo = d.memo("따로 있는 글", [20.0, 320.0]);
    let n = d.app.nodes.iter_mut().find(|n| n.id == card).unwrap();
    n.note_inputs = vec![table, memo];
    d.app.refresh_note_feeds();
    d.app.selected = [card].into();
    d.app.pick_notes([table]);
    let text = d.app.copy_selection().unwrap();
    let steps = d.app.undo.len();
    assert!(d.app.paste_text(&text, None));
    d.idle();
    assert_eq!(d.app.undo.len(), steps + 1);
    assert_eq!((d.app.nodes.len(), d.app.notes.len()), (2, 3));
    let new_card = d.app.nodes.last().unwrap();
    let new_table = d.app.notes.last().unwrap();
    assert_ne!(new_table.id, table);
    assert_eq!(
        new_card.note_inputs,
        [new_table.id],
        "not the memo left behind"
    );
    assert_eq!(
        new_table.table.as_ref().unwrap().rows,
        d.note(table).table.as_ref().unwrap().rows
    );
    // As far from one another as they were.
    let gap = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let was = gap(d.place(card), d.note(table).pos);
    assert!(moved(was, gap(new_card.pos, new_table.pos), [0.0, 0.0]));
    assert_eq!(d.app.selected, [new_card.id].into());
    assert_eq!(d.app.notes_picked(), [new_table.id]);

    // A memo alone, as another window would paste it.
    d.app.selected.clear();
    d.app.drop_notes();
    d.app.select_note(memo);
    let text = d.app.copy_selection().unwrap();
    d.app.clip = None;
    assert!(d.app.paste_text(&text, None));
    assert_eq!(d.app.notes.last().unwrap().text, "따로 있는 글");
    assert_eq!(d.app.nodes.len(), 2);
    // Duplicated in place.
    d.app.drop_notes();
    d.app.selected = [card].into();
    d.app.pick_notes([memo]);
    let count = (d.app.nodes.len(), d.app.notes.len());
    d.app.clone_picked();
    assert_eq!(
        (d.app.nodes.len(), d.app.notes.len()),
        (count.0 + 1, count.1 + 1)
    );
}

/// A group's frame takes the notes in it along; "select all" picks them too.
#[test]
fn a_group_moves_its_notes() {
    let mut d = Desk::new();
    let card = d.card("안", [380.0, 120.0]);
    let memo = d.memo("안에 있는 글", [40.0, 120.0]);
    let out = d.memo("밖에 있는 글", [40.0, 1_200.0]);
    d.app.selected = [card].into();
    d.app.pick_notes([memo]);
    assert!(d.app.group_selected());
    let g = d.app.groups[0].clone();
    let m = d.note(memo);
    assert!(g.contains(m.pos, m.size), "{:?} {:?}", g.rect, m.pos);
    assert_eq!(d.app.group_notes(g.id), [memo]);
    d.idle();
    let (a, b, c) = (d.place(card), d.note(memo).pos, d.note(out).pos);
    let z = d.app.zoom;
    let bar = Pos2::new(
        d.app.canvas[0] + (g.rect[0] + g.rect[2]) * 0.5 * z,
        d.app.canvas[1] + (g.rect[1] + 8.0) * z,
    );
    d.drag(bar, egui::vec2(0.0, 40.0));
    assert!(
        moved(a, d.place(card), [0.0, 40.0 / z]),
        "{:?}",
        d.place(card)
    );
    assert!(moved(b, d.note(memo).pos, [0.0, 40.0 / z]));
    assert_eq!(d.note(out).pos, c);
    d.app.select_all();
    d.idle();
    assert_eq!(d.app.notes_picked(), [memo, out]);
    assert_eq!(d.app.selected.len(), 1);
    d.key(Key::Escape, Modifiers::NONE);
    assert!(d.app.notes_picked().is_empty() && d.app.selected.is_empty());
}

/// Cells copied from a spreadsheet become a table; words are a card, as they were.
#[test]
fn pasted_cells_are_a_table() {
    let mut d = Desk::new();
    assert!(d.app.paste_text("품목\t1월\t2월\r\n사과\t3\t\r\n", None));
    assert!(d.app.nodes.is_empty());
    let table = d.app.notes[0].table.as_ref().unwrap();
    assert_eq!((table.rows.len(), table.cols()), (2, 3));
    assert_eq!(table.rows[1][0], "사과");
    assert!(d.app.paste_text("표가 아닌 글", None));
    assert_eq!((d.app.nodes.len(), d.app.notes.len()), (1, 1));
}

/// Several values of a column, ticked one after another in the table's menu.
#[test]
fn a_table_is_filtered_by_several_values() {
    let mut d = Desk::new();
    let rows: &[&[&str]] = &[
        &["과일", "수량"],
        &["사과", "10"],
        &["배", "9"],
        &["감", "100"],
        &["사과", "7"],
        &["", "1"],
    ];
    let id = d.table(rows, [20.0, 60.0]);
    let table = d.note(id).table.clone().unwrap();
    assert_eq!(
        table.column_values(0, 9),
        (vec!["감", "배", "사과", ""], false)
    );
    assert_eq!(table.column_values(1, 9).0, ["1", "7", "9", "10", "100"]);
    assert_eq!(table.column_values(1, 2).0.len(), 2);
    assert!(table.column_values(1, 2).1);

    let shown = |d: &Desk| d.note(id).table.as_ref().unwrap().shown_rows();
    let at = (d.painted().into_iter())
        .find(|(t, _)| t == "사과")
        .unwrap()
        .1;
    let at = at.center();
    right_click(&mut d.app, &mut d.frame, &d.ctx, at);
    d.hover("정렬·거르기");
    d.hover("여러 값으로 거르기");
    assert!(d.has("(빈 칸)"));
    d.press("모두 끄기");
    d.idle();
    assert_eq!(shown(&d), [0], "the menu stays open for the next");
    d.press("사과");
    d.idle();
    d.press("감");
    d.idle();
    assert_eq!(shown(&d), [0, 1, 3, 4]);
    assert!(d.app.status.contains('2'), "{}", d.app.status);
    d.press("사과");
    d.idle();
    assert_eq!(shown(&d), [0, 3]);
    d.press("모두 켜기");
    d.idle();
    assert!(d.note(id).table.as_ref().unwrap().filter.is_none());
    // The last one ticked again is no filter any more.
    d.app.table_filter_tick(id, 0, "배");
    assert_eq!(shown(&d), [0, 1, 3, 4, 5]);
    d.app.table_filter_tick(id, 0, "배");
    assert!(d.note(id).table.as_ref().unwrap().filter.is_none());
}

/// With its top above the view a long table shows its header over the rows; a right click on
/// it is about the header's cell, and a click there does not open the cell under it.
#[test]
fn a_long_tables_header_stays_in_sight() {
    let mut d = Desk::new();
    let mut rows = vec![vec!["품목이름".to_string(), "수량값".to_string()]];
    rows.extend((1..60).map(|i| vec![format!("줄{i}"), format!("{i}")]));
    let id = d
        .app
        .add_table_from_rows(rows, Some([40.0, 120.0]), "")
        .unwrap();
    d.app.note_cell = None;
    d.idle();
    let heads = |d: &mut Desk| {
        let mut texts = d.painted();
        texts.retain(|(t, _)| t == "품목이름");
        let mut places: Vec<egui::Rect> = texts.into_iter().map(|(_, r)| r).collect();
        // Its weight is a second drawing beside the first.
        places.dedup_by(|a, b| a.center().distance(b.center()) < 2.0);
        places
    };
    let top = d.app.central_rect.unwrap()[1];
    assert_eq!(heads(&mut d).len(), 1);
    d.app.canvas[1] -= 600.0;
    d.idle();
    let kept = heads(&mut d);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(
        (top..top + 40.0).contains(&kept[0].min.y),
        "{kept:?}, {top}"
    );
    let on = kept[0].center();
    d.click(on, false);
    assert_eq!(d.app.note_cell, None, "typing in a cell under it");
    right_click(&mut d.app, &mut d.frame, &d.ctx, on);
    d.hover("정렬·거르기");
    d.press("큰 값부터 정렬");
    d.idle();
    let table = d.note(id).table.as_ref().unwrap();
    assert_eq!(table.rows[0][0], "품목이름");
    assert_eq!(table.rows[1][0], "줄9");
    // Under it a row is there as before.
    let row = on + egui::vec2(0.0, 60.0);
    d.click(row, false);
    assert!(d.app.note_cell.is_some_and(|(n, r, _)| n == id && r > 5));
    // Not a header any more: nothing is kept.
    d.app.note_cell = None;
    d.app.table_header(id);
    d.idle();
    assert!(heads(&mut d).is_empty());
}

fn answered(d: &mut Desk, text: Result<&str, &str>) -> String {
    let id = d.app.nodes[0].id;
    d.app.run_batch();
    d.app.pending.clear();
    let done = match text {
        Ok(t) => JobResult::Text(t.into()),
        Err(e) => JobResult::Error(crate::run::JobError::Other(e.to_string())),
    };
    answer(&mut d.app, id, done);
    d.app.runctl.last_run_id.clone().unwrap()
}

/// The history is searched by the answers too; "failed only" leaves the runs with a failure.
/// What is not listed is not deleted with the rest.
#[test]
fn the_run_history_is_searched() {
    let mut d = Desk::new();
    d.card("날씨 묻기", [420.0, 40.0]);
    d.app.nodes[0].retries = 0;
    let first = answered(&mut d, Ok("서울은 맑음"));
    let second = answered(&mut d, Ok("부산은 흐림 Cloudy"));
    let third = answered(&mut d, Err("서버가 답하지 않습니다"));
    d.app.runctl.history_open = true;
    d.app.runctl.history = None;
    d.idle();
    let listed = |d: &mut Desk| {
        let boxes = |n: &egui::accesskit::Node| {
            n.role() == egui::accesskit::Role::CheckBox
                && n.label().is_some_and(|l| l.contains(':'))
        };
        all_widgets(&mut d.app, &mut d.frame, &d.ctx, boxes).len()
    };
    assert_eq!(listed(&mut d), 3);
    d.app.runctl.history_find = "cloudy".into();
    d.idle();
    assert_eq!(listed(&mut d), 1);
    let hits = &d.app.runctl.history_hits.as_ref().unwrap().ids;
    assert_eq!(*hits, [second.clone()].into());
    assert!(d.has("3개 중 1개") || d.painted().iter().any(|(t, _)| t == "3개 중 1개"));
    assert!(!d.has("전체 삭제"));
    d.press("전체 선택");
    assert_eq!(d.app.runctl.history_marked, [second.clone()].into());
    d.app.runctl.history_find = "맑음".into();
    d.idle();
    assert!(
        d.app.runctl.history_marked.is_empty(),
        "a hidden one stays ticked"
    );
    let hits = &d.app.runctl.history_hits.as_ref().unwrap().ids;
    assert_eq!(*hits, [first].into());
    // By the node's name, all of them; none for words nobody wrote.
    d.app.runctl.history_find = "날씨".into();
    d.idle();
    assert_eq!(listed(&mut d), 3);
    d.app.runctl.history_find = "없는 말".into();
    d.idle();
    assert_eq!(listed(&mut d), 0);
    d.app.runctl.history_find.clear();
    d.press("실패만");
    d.idle();
    assert_eq!(listed(&mut d), 1);
    d.press("전체 선택");
    assert_eq!(d.app.runctl.history_marked, [third].into());
}

/// A canvas with its files opens as a new document with them in place, and nothing of the
/// file it came from is written over.
#[test]
fn a_bundle_opens_with_its_files() {
    let mut d = Desk::new();
    let dir = crate::attach::tests::TestDir::new("bundle-open");
    let picture = dir.0.join("사진.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]))
        .save(&picture)
        .unwrap();
    let sheet = dir.0.join("매출.csv");
    std::fs::write(&sheet, "월,값\n1월,3").unwrap();
    let id = d.card("분석", [420.0, 40.0]);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.attachments = vec![sheet.display().to_string()];
    d.app.add_image_note(&picture, Some([20.0, 60.0])).unwrap();
    let to = dir.0.join("묶음.zip");
    d.app.export_bundle(&to);
    d.idle();
    assert!(d.app.status.contains("2개를 묶어"), "{}", d.app.status);
    assert!(crate::state::is_canvas_file(&to.display().to_string()));

    let mut other = Desk::new();
    other.app.request_open(to.clone());
    other.idle();
    assert_eq!(other.app.nodes.len(), 1, "{}", other.app.status);
    let files = &other.app.nodes[0].attachments;
    assert_eq!(files.len(), 1);
    assert_ne!(files[0], sheet.display().to_string());
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "월,값\n1월,3");
    let image = other.app.notes[0].image.clone().unwrap();
    assert!(crate::media::is_own_media(&image), "{image}");
    assert!(std::path::Path::new(&image).is_file());
    assert_eq!(
        other.app.config.doc_path, "",
        "saving would write over the bundle"
    );
    assert!(other.app.untrusted, "it is somebody else's");
}

fn told(d: &mut Desk, json: &str, sent: Sent) -> Turn {
    d.app.assist_follow_doc();
    let id = 900 + d.app.assist.turns.len() as u64;
    d.app.assist.turns.push(Turn {
        id,
        ask: "부탁".into(),
        ..Turn::default()
    });
    d.app.take_reply(id, read_reply(json).unwrap(), sent);
    d.app.assist.turns.last().unwrap().clone()
}

fn context(d: &Desk) -> (String, Sent) {
    let (blocks, sent) = d
        .app
        .assist_context("", &[], &[], crate::store::Provider::Claude);
    let text: Vec<String> = blocks.iter().map(|b| b.text.clone()).collect();
    (text.join("\n"), sent)
}

/// The assistant is told the memos and tables, makes a table and a memo in one undo step,
/// and links one to the node it adds with it.
#[test]
fn the_assistant_reads_and_makes_notes() {
    let mut d = Desk::new();
    d.app.untrusted = false;
    let card = d.card("요약", [420.0, 40.0]);
    let table = d.table(&[&["품목", "값"], &["사과", "3"]], [20.0, 60.0]);
    let memo = d.memo("비밀 아님: 금요일까지", [20.0, 320.0]);
    let (text, sent) = context(&d);
    assert!(
        text.contains(&format!("[note {table}] table, 2 rows x 2 columns")),
        "{text}"
    );
    assert!(text.contains("사과\t3") && text.contains("금요일까지"));
    assert_eq!(sent.notes.len(), 2);

    let steps = d.app.undo.len();
    let new = d.app.next_id;
    let json = format!(
        r#"{{"answer":"만들었습니다.","nodes":[{{"title":"가격 분석","prompt":"표를 보고 가장 비싼 것을 말하세요.","mode":"normal","inputs":[]}}],
        "notes":[{{"id":0,"text":"","rows":[["음료","가격"],["라테",5000]],"read_by":[{new},{card}]}},
                 {{"id":0,"text":"살 것\n우유","rows":[],"read_by":[]}},
                 {{"id":0,"text":"","rows":[],"read_by":[]}}]}}"#
    );
    let turn = told(&mut d, &json, sent.clone());
    assert_eq!(d.app.undo.len(), steps + 1, "one step: {:?}", turn.did);
    assert_eq!(d.app.notes.len(), 4);
    let made = &d.app.notes[2];
    assert_eq!(made.table.as_ref().unwrap().rows[1][1], "5000");
    assert_eq!(d.app.notes[3].text, "살 것\n우유");
    let readers: Vec<usize> = (d.app.nodes.iter())
        .filter(|n| n.note_inputs.contains(&made.id))
        .map(|n| n.id)
        .collect();
    assert_eq!(readers.len(), 2, "{:?}", turn.notes);
    assert!(readers.contains(&card));
    let said: Vec<&str> = turn.did.iter().map(|d| d.text.as_str()).collect();
    assert!(said.contains(&"표 추가: 2행 × 2열"), "{said:?}");
    assert!(said.contains(&"메모 추가: 살 것"), "{said:?}");
    assert!(d.app.note_focus.is_none() && d.app.note_cell.is_none());
    // Neither lies on a card or another note.
    d.idle();
    let boxes: Vec<egui::Rect> = (d.app.notes.iter().map(|n| (n.pos, n.size)))
        .chain(d.app.nodes.iter().map(|n| n.spot(d.app.zoom)))
        .map(|(p, s)| egui::Rect::from_min_size(p.into(), s.into()))
        .collect();
    for (i, a) in boxes[2..4].iter().enumerate() {
        let on = |(j, b): (usize, &egui::Rect)| j != i + 2 && a.shrink(1.0).intersects(*b);
        assert!(!boxes.iter().enumerate().any(on), "{boxes:?}");
    }
    d.app.undo();
    assert_eq!((d.app.notes.len(), d.app.nodes.len()), (2, 1));

    // Those there are changed; one the person wrote in since is not written over.
    let (_, sent) = context(&d);
    let json = format!(
        r#"{{"answer":"고쳤습니다.","notes":[
        {{"id":{table},"text":"","rows":[["품목","값"],["사과","4"],["배","5"]],"read_by":[]}},
        {{"id":{memo},"text":"월요일까지","rows":[],"read_by":[]}}]}}"#
    );
    let turn = told(&mut d, &json, sent.clone());
    assert_eq!(d.note(memo).text, "월요일까지");
    let rows = &d.note(table).table.as_ref().unwrap().rows;
    assert_eq!((rows.len(), rows[2][0].as_str()), (3, "배"));
    assert!(
        turn.did.iter().any(|d| d.text == "표 고침: 3행 × 2열"),
        "{:?}",
        turn.did
    );
    let turn = told(&mut d, &json, sent);
    assert!(turn.did.is_empty(), "the same again: {:?}", turn.did);
    let (_, sent) = context(&d);
    let n = d.app.notes.iter_mut().find(|n| n.id == memo).unwrap();
    n.text = "그 사이에 내가 쓴 글".into();
    let json = format!(r#"{{"answer":"고쳤습니다.","notes":[{{"id":{memo},"text":"덮는 글"}}]}}"#);
    let turn = told(&mut d, &json, sent);
    assert_eq!(d.note(memo).text, "그 사이에 내가 쓴 글");
    assert_eq!(turn.notes.len(), 1, "{:?}", turn.notes);
}

/// Changes that wait for a look are listed first, and nothing is made until then; a note cut
/// short or with a key in it is not written over.
#[test]
fn held_notes_wait_and_partly_read_ones_stay() {
    let mut d = Desk::new();
    d.app.config.assist.apply = false;
    d.app.untrusted = false;
    let long = d.memo(&"긴 글입니다. ".repeat(3_000), [20.0, 60.0]);
    let key = d.memo(
        "키는 sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 입니다",
        [20.0, 320.0],
    );
    let (text, sent) = context(&d);
    assert!(text.contains("only its beginning"));
    assert!(
        !text.contains("abcdefghijklmnopqrstuvwxyz"),
        "the key went along"
    );
    assert!(sent.notes.is_empty(), "{:?}", sent.notes);
    let json = format!(
        r#"{{"answer":"했습니다.","notes":[{{"id":{long},"text":"짧은 글"}},{{"id":{key},"text":"키"}},{{"id":0,"text":"새 메모"}}]}}"#
    );
    let turn = told(&mut d, &json, sent);
    let shown = turn.review.unwrap().shown;
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].text, "메모 추가: 새 메모");
    assert_eq!(d.app.notes.len(), 2);
    d.app.settle_review(turn.id, true);
    assert_eq!(d.app.notes.len(), 3);
    assert!(d.note(long).text.starts_with("긴 글입니다."));
    assert!(d.note(key).text.contains("sk-ant"));
}

/// The tips on a nearly empty canvas ran through the words of a table lying under them.
#[test]
fn the_tips_make_way_for_a_memo() {
    const TIP: &str = "휠: 확대/축소 · 긴 글 위는 내용 스크롤";
    let mut d = Desk::new();
    let says = |d: &mut Desk| d.painted().iter().any(|(t, _)| t == TIP);
    let id = d.memo("회의는 3시", [600.0, 400.0]);
    assert!(says(&mut d), "a memo elsewhere took the tips away");
    let c = d.app.central_rect.unwrap();
    let at = [c[0] + 20.0 - d.app.canvas[0], c[1] + 40.0 - d.app.canvas[1]];
    d.app.notes.iter_mut().find(|n| n.id == id).unwrap().pos = at;
    d.idle();
    assert!(!says(&mut d), "the tips run through the memo");
    d.app.notes.iter_mut().find(|n| n.id == id).unwrap().pos = [600.0, 400.0];
    d.idle();
    assert!(says(&mut d), "the tips never came back");
}

/// Opening, moving or closing the widget is kept by the app, and is no change to the document.
#[test]
fn the_widget_leaves_the_document_saved() {
    let mut d = Desk::new();
    d.card("일", [60.0, 260.0]);
    d.idle();
    d.app.config.doc_path = "C:/nowhere/보고서.symphony".into();
    let quiet = |d: &mut Desk| {
        (d.app.dirty, d.app.doc_dirty) = (false, false);
        (d.app.copy_behind, d.app.copy_owed) = (false, false);
    };
    let kept = |d: &mut Desk, what: &str| {
        assert!(d.app.copy_behind, "{what}: nothing would write it down");
        d.app.last_save = std::time::Instant::now() - std::time::Duration::from_secs(9);
        d.app.autosave(false);
        d.app.autosaver.wait();
        assert!(!d.app.copy_behind, "{what}: not written");
        assert!(!d.app.doc_dirty, "{what}: the document is called unsaved");
    };
    quiet(&mut d);
    d.app.open_widget();
    kept(&mut d, "opened");
    quiet(&mut d);
    d.app.close_widget();
    kept(&mut d, "closed");
    quiet(&mut d);
    d.app.mark_dirty();
    d.app.autosave(false);
    assert!(
        d.app.doc_dirty,
        "a change of the canvas is one of the document"
    );
}
