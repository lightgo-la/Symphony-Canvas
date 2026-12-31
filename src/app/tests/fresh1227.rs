//! 12-27: the AI analysis begins anew with the canvas, a symbol has its name over it, run
//! records can be deleted, and every line of a memo has a side of its own.
use super::canvas_tables::{click_named, right_click, tap, type_in};
use super::*;
use crate::liveai::Kind;
use crate::memofont::MemoTarget;
use crate::node::CardView;
use crate::node::TextAlign::{self, Center, Left, Right};
use egui::{Key, Modifiers, Pos2};

struct Desk {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

/// A text as it was painted, and where.
struct Painted {
    at: Pos2,
    galley: std::sync::Arc<egui::Galley>,
    clip: egui::Rect,
}

impl Painted {
    /// The words of row `i`, left and right edge on screen.
    fn row(&self, i: usize) -> [f32; 2] {
        let r = &self.galley.rows[i];
        let words = |g: &&egui::epaint::text::Glyph| !g.chr.is_whitespace();
        let x = self.at.x + r.pos.x;
        let first = r.glyphs.iter().find(words).unwrap();
        let last = r.glyphs.iter().rfind(words).unwrap();
        [x + first.pos.x, x + last.max_x()]
    }

    fn rect(&self) -> egui::Rect {
        self.galley.rect.translate(self.at.to_vec2())
    }

    /// The middle of the gap before letter `n` of row `i`.
    fn before(&self, i: usize, n: usize) -> Pos2 {
        let r = &self.galley.rows[i];
        let x = r.glyphs.get(n).map_or(r.size.x, |g| g.pos.x);
        self.at + r.pos.to_vec2() + egui::vec2(x, r.height() / 2.0)
    }
}

impl Desk {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        app.nodes.clear();
        app.config.provider = crate::store::Provider::Mock;
        app.config.live_ai_web = false;
        app.config.live_ai_auto = false;
        app.config.assist.button = false;
        let mut d = Self { app, frame, ctx };
        d.idle();
        d
    }

    fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn named(&mut self, name: &str) {
        click_named(&mut self.app, &mut self.frame, &self.ctx, name);
    }

    fn has(&mut self, name: &str) -> bool {
        any_widget(&mut self.app, &mut self.frame, &self.ctx, labelled(name)).is_some()
    }

    fn click(&mut self, at: Pos2) {
        left_click(&mut self.app, &mut self.frame, &self.ctx, at);
    }

    fn type_in(&mut self, text: &str) {
        type_in(&mut self.app, &mut self.frame, &self.ctx, text);
    }

    fn tap(&mut self, key: Key, mods: Modifiers) {
        tap(&mut self.app, &mut self.frame, &self.ctx, key, mods);
    }

    /// The texts painted in one frame that `want` takes.
    fn painted(&mut self, want: impl Fn(&str) -> bool) -> Vec<Painted> {
        let input = frame_input(screen_rect(), vec![]);
        let out = crate::theme::test_pass(&self.ctx, input, |ctx| {
            App::update(&mut self.app, ctx, &mut self.frame);
        });
        out.shapes
            .into_iter()
            .filter_map(|c| match c.shape {
                egui::Shape::Text(s) if want(s.galley.text()) => Some(Painted {
                    at: s.pos,
                    galley: s.galley,
                    clip: c.clip_rect,
                }),
                _ => None,
            })
            .collect()
    }

    /// Cards that have answered, and an analysis of the answers.
    fn answered(n: usize) -> Self {
        let mut d = Self::new();
        for i in 0..n {
            let id = add_card(&mut d.app, &format!("카드 {i}"));
            d.app.nodes[i].output = format!("결과 {i}");
            assert_eq!(id, d.app.nodes[i].id);
        }
        d.analyse();
        assert_eq!(d.app.live_ai.answers.len(), 1);
        d
    }

    fn analyse(&mut self) {
        self.app.start_live_ai_all(Kind::Summary);
        live_ai_to_end(&mut self.app);
    }

    fn ids(&self) -> Vec<u64> {
        self.app.live_ai.answers.iter().map(|a| a.id).collect()
    }

    /// Answers every card that is waiting, until the run is over.
    fn run_to_end(&mut self) {
        let start = std::time::Instant::now();
        while self.app.batch.is_active() {
            assert!(start.elapsed() < Duration::from_secs(30), "hung");
            self.app.poll_jobs();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.idle();
    }
}

pub(super) fn add_card(app: &mut App, title: &str) -> usize {
    app.add_node(title.to_string(), "질문".to_string(), true);
    app.nodes.last().unwrap().id
}

// ── The AI analysis ──

/// A run of everything by a person: the answers about the last results go, with no record of
/// them left; the pinned one stays.
#[test]
fn a_run_of_everything_begins_the_analysis_anew() {
    let mut d = Desk::answered(2);
    d.app.nodes[0].output = "다른 결과".into();
    d.analyse();
    let ids = d.ids();
    assert_eq!(ids.len(), 2);
    let pinned = d.app.live_ai.answers[0].id;
    d.app.live_ai.answers[0].pinned = true;
    d.app.live_ai.follow_open = Some(ids[1]);
    d.app.live_ai.follow_text = "이어서 물을 말".into();
    d.app.live_ai.window = true;
    d.app.run_batch();
    assert!(
        d.app.batch.is_active() || !d.app.pending.is_empty(),
        "it runs"
    );
    assert_eq!(d.ids(), [pinned]);
    assert!(d.app.live_ai.away.is_empty(), "a record of them is left");
    assert!(d.app.live_ai.window, "open for the new answers");
    assert!(d.app.live_ai.follow_open.is_none() && d.app.live_ai.follow_text.is_empty());
    // They are not in the file: a new start is one after the app was closed too.
    assert_eq!(d.app.snapshot().extras.ai_answers.len(), 1);
    d.run_to_end();
    // Nor does an undo of something else bring them.
    d.app.push_undo();
    d.app.nodes[0].title = "새 이름".into();
    d.app.undo();
    assert_eq!(d.ids(), [pinned]);
}

/// The app started again: the analysis of the time before is not there, but for what was
/// pinned. Its own file lets go of the others too, and the document is not changed by it.
#[test]
fn a_start_of_the_app_has_no_answers_of_the_time_before() {
    let mut d = Desk::answered(2);
    d.app.nodes[0].output = "다른 결과".into();
    d.analyse();
    let kept = d.app.live_ai.answers[0].text.clone();
    d.app.live_ai.answers[0].pinned = true;
    d.app.live_ai.answers[1].subject = "지난 분석".into();
    assert!(d.app.save_now(), "{}", d.app.status);
    let path = crate::store::store_path().unwrap();
    let file = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
    assert!(file(&path).contains("지난 분석"), "setup: it was saved");
    // A file the person saved is opened with all it has.
    let saved = d.app.snapshot();

    let mut again = Desk::new();
    // As after the settings were seen once: nothing else is there to be saved.
    assert!(again.app.restore(), "{}", again.app.status);
    assert_eq!(again.app.nodes.len(), 2, "the canvas itself is back");
    assert!(again.app.has_results());
    let texts: Vec<&str> = (again.app.live_ai.answers.iter().map(|a| a.text.as_str())).collect();
    assert_eq!(texts, [kept.as_str()]);
    assert!(again.app.live_ai.away.is_empty());
    assert!(again.app.copy_behind, "the app's file still holds them");
    assert!(again.app.save_now(), "{}", again.app.status);
    assert!(
        !file(&path).contains("지난 분석"),
        "its file still has them"
    );

    again.app.apply_doc(saved);
    assert_eq!(again.app.live_ai.answers.len(), 2, "a file has its answers");
}

/// A start that lets go of nothing has nothing to write for it.
#[test]
fn a_start_without_answers_writes_nothing_for_them() {
    let mut d = Desk::answered(1);
    d.app.live_ai.answers[0].pinned = true;
    assert!(d.app.save_now(), "{}", d.app.status);
    let mut again = Desk::new();
    again.app.copy_behind = false;
    assert!(again.app.restore(), "{}", again.app.status);
    assert_eq!(again.ids().len(), 1);
    assert!(!again.app.copy_behind);
}

/// Runs that are not a new start keep them: one card, a schedule, an MCP caller, a
/// comparison; and a run that did not begin.
#[test]
fn other_runs_keep_the_answers() {
    let mut d = Desk::answered(2);
    let id = d.app.nodes[0].id;
    d.app.selected = [id].into_iter().collect();
    d.app.run_selected();
    assert_eq!(d.app.live_ai.answers.len(), 1, "one card");
    d.run_to_end();
    d.app.runctl.unattended = true;
    d.app.run_batch();
    assert_eq!(d.app.live_ai.answers.len(), 1, "on a schedule");
    d.run_to_end();
    d.app.runctl.unattended = false;
    d.app.runctl.called = true;
    d.app.run_batch();
    assert_eq!(d.app.live_ai.answers.len(), 1, "a caller's");
    d.run_to_end();
    d.app.runctl.called = false;
    // Nothing to run: every card is off.
    d.app.nodes.iter_mut().for_each(|n| n.enabled = false);
    d.app.run_batch();
    assert_eq!(d.app.live_ai.answers.len(), 1, "it did not begin");
}

/// Every card deleted, or every output cleared: what the answers are about is gone, and so
/// are they. Undone, both are back; redone, both are gone again.
#[test]
fn the_answers_go_and_come_back_with_the_results() {
    let _tall = TallWindow::new();
    let mut d = Desk::answered(2);
    let ids: Vec<usize> = d.app.nodes.iter().map(|n| n.id).collect();
    let answer = d.ids();
    d.app.delete_nodes(&ids[..1]);
    assert_eq!(d.ids(), answer, "one card still has a result");
    d.app.delete_nodes(&ids[1..]);
    assert!(d.ids().is_empty());
    d.app.undo();
    assert_eq!(d.ids(), answer);
    d.app.redo();
    assert!(d.ids().is_empty() && !d.app.has_results());
    d.app.undo();
    assert_eq!(d.ids(), answer);

    // The menu's button, which asks first.
    d.app.undo();
    d.app.menu_page = Some(crate::menupage::MenuPage::Node);
    d.idle();
    d.named("출력 지우기");
    assert_eq!(d.ids(), answer, "one press");
    d.named("지우기 확인");
    assert!(!d.app.has_results());
    assert!(d.ids().is_empty());
    d.app.undo();
    assert!(d.app.has_results());
    assert_eq!(d.ids(), answer);
    // Taken back by an undo of something else: answers put away by a run stay away.
    d.app.run_batch();
    d.run_to_end();
    assert!(d.ids().is_empty());
    d.app.push_undo();
    d.app.nodes[0].title = "새 이름".into();
    d.app.undo();
    assert!(d.ids().is_empty(), "a rename undone");
}

/// The same question about the same results: shown again while its answer is listed, asked
/// anew after a new start.
#[test]
fn the_same_question_after_a_new_start_is_asked_anew() {
    let mut d = Desk::answered(2);
    let old = d.ids();
    d.app.start_live_ai_all(Kind::Summary);
    assert!(d.app.live_ai.job.is_none(), "nothing is asked");
    assert_eq!(d.ids(), old);
    assert!(d.app.live_ai.start_over(false));
    d.app.start_live_ai_all(Kind::Summary);
    assert!(d.app.live_ai.job.is_some(), "the old answer came back");
    live_ai_to_end(&mut d.app);
    assert_eq!(d.ids().len(), 1);
    assert!(!old.contains(&d.ids()[0]));
}

/// Answers that went with the last result come back with it through steps in between, and no
/// longer once everything was run anew.
#[test]
fn a_new_run_ends_what_an_undo_could_bring_back() {
    let mut d = Desk::answered(1);
    let first = d.app.nodes[0].id;
    let answer = d.ids();
    d.app.delete_nodes(&[first]);
    add_card(&mut d.app, "빈 카드");
    d.app.undo();
    assert!(d.ids().is_empty(), "there is no result yet");
    d.app.undo();
    assert_eq!(d.ids(), answer);
    d.app.delete_nodes(&[first]);
    add_card(&mut d.app, "새 카드");
    assert_eq!(d.app.live_ai.away.len(), 1);
    d.app.run_batch();
    d.run_to_end();
    assert!(d.ids().is_empty() && d.app.live_ai.away.is_empty());
}

/// A new canvas keeps nothing of the last one's analysis.
#[test]
fn a_new_canvas_has_no_answers_of_the_last_one() {
    let mut d = Desk::answered(1);
    d.app.delete_nodes(&[d.app.nodes[0].id]);
    add_card(&mut d.app, "새 카드");
    d.app.nodes[0].output = "새 결과".into();
    d.analyse();
    d.app.live_ai.answers[0].pinned = true;
    assert_eq!((d.ids().len(), d.app.live_ai.away.len()), (1, 1));
    d.app.live_ai.window = true;
    d.app.live_ai.follow_text = "물을 말".into();
    d.app.reset_workspace();
    assert!(d.ids().is_empty() && d.app.live_ai.away.is_empty());
    assert!(d.app.live_ai.follow_text.is_empty() && !d.app.live_ai.window);
    d.app.results_open = true;
    d.app.results_tab = crate::rightpage::RightPage::Ai;
    d.idle();
    assert!(!d.has("AI 답 1개") && !d.has("AI 결과 창 열기"));
}

/// The request in flight stops with the results it reads; a failed one's words are not kept.
#[test]
fn a_new_start_stops_the_request_in_flight() {
    let mut d = Desk::answered(1);
    d.app.live_ai.answers[0].error = Some("실패".into());
    d.app.nodes[0].output = "바뀐 결과".into();
    d.app.start_live_ai_all(Kind::Report);
    assert!(d.app.live_ai.job.is_some());
    d.app.run_batch();
    assert!(d.app.live_ai.job.is_none());
    assert!(d.ids().is_empty() && d.app.live_ai.away.is_empty());
}

// ── A symbol's name ──

/// The name is over the picture whether or not it is picked, near and far; while it is typed
/// in, its box is there in its place.
#[test]
fn a_symbol_has_its_name_over_it() {
    let mut d = Desk::new();
    let id = add_card(&mut d.app, "시세 조사");
    let n = &mut d.app.nodes[0];
    n.set_view(CardView::Image);
    n.symbol_text = "아래 글".into();
    n.pos = [420.0, 300.0];
    d.idle();
    for zoom in [1.0, 0.4, 0.25] {
        d.app.zoom = zoom;
        d.app.canvas = [500.0 - 420.0 * zoom, 300.0 - 300.0 * zoom];
        d.app.selected.clear();
        d.idle();
        let r = d.app.nodes[0].last_rect.unwrap();
        let name = d.painted(|s| s == "시세 조사");
        assert_eq!(name.len(), 1, "at {zoom}");
        let at = name[0].rect();
        assert!(at.bottom() <= r[1] + 0.5, "at {zoom}: {at:?} over {r:?}");
        assert!(at.bottom() > r[1] - 12.0, "at {zoom}: far from it");
        let middle = (r[0] + r[2]) / 2.0;
        assert!((at.center().x - middle).abs() < 1.5, "at {zoom}: {at:?}");
        assert!(name[0].clip.contains_rect(at), "at {zoom}: cut off");
        let below = d.painted(|s| s == "아래 글");
        assert!(below[0].rect().top() >= r[3], "at {zoom}");
        // Without words of its own there is nothing under it, nor a patch for them.
        d.app.nodes[0].symbol_text.clear();
        d.idle();
        assert!(d.painted(str::is_empty).is_empty(), "at {zoom}");
        d.app.nodes[0].symbol_text = "아래 글".into();
        // Picked, it does not show a second time.
        d.app.selected.insert(id);
        d.idle();
        assert_eq!(d.painted(|s| s == "시세 조사").len(), 1, "at {zoom}");
    }
    d.app.zoom = 1.0;
    d.app.canvas = [80.0, 0.0];
    d.idle();
    d.tap(Key::F2, Modifiers::NONE);
    d.idle();
    let field = d
        .ctx
        .read_response(egui::Id::unique(("card-title", id)))
        .expect("the title's box");
    assert!(d.ctx.memory(|m| m.has_focus(field.id)));
    let r = d.app.nodes[0].last_rect.unwrap();
    assert!(field.rect.bottom() <= r[1] + 0.5, "{:?} {r:?}", field.rect);
    let shown = d.painted(|s| s == "시세 조사");
    assert_eq!(shown.len(), 1, "in the box only");
    assert_eq!(d.painted(|s| s == "아래 글").len(), 1);
}

/// A long name takes two lines, upward, and ends in "…"; a group made around symbols has
/// room for the names.
#[test]
fn a_long_name_goes_upward_and_a_group_holds_it() {
    let mut d = Desk::new();
    let id = add_card(&mut d.app, &"아주 긴 이름 ".repeat(12));
    d.app.nodes[0].set_view(CardView::Image);
    d.app.nodes[0].pos = [420.0, 300.0];
    d.idle();
    let r = d.app.nodes[0].last_rect.unwrap();
    let name = &d.painted(|s| s.starts_with("아주 긴 이름"))[0];
    assert_eq!(name.galley.rows.len(), 2);
    assert!(name.galley.elided);
    assert!(name.rect().bottom() <= r[1] + 0.5);
    let up = (r[1] - name.rect().top()) / d.app.zoom;
    d.app.selected.insert(id);
    let top = d.app.nodes[0].pos[1];
    assert!(d.app.group_selected());
    let bar = 28.0;
    assert!(
        d.app.groups[0].rect[1] + bar <= top - up + 0.5,
        "the name reaches {up} up, the group from {}",
        top - d.app.groups[0].rect[1]
    );
}

// ── Run records ──

/// Runs one card `n` times; the ids of the records, oldest first.
fn runs(d: &mut Desk, n: usize) -> Vec<String> {
    if d.app.nodes.is_empty() {
        add_card(&mut d.app, "카드");
    }
    let id = d.app.nodes[0].id;
    (0..n)
        .map(|i| {
            d.app.run_batch();
            d.app.pending.clear();
            answer(&mut d.app, id, JobResult::Text(format!("답 {i}")));
            assert!(d.app.runctl.record.is_none(), "it ended");
            d.app.runctl.last_run_id.clone().unwrap()
        })
        .collect()
}

fn files() -> Vec<String> {
    let dir = crate::runctl::runs_dir().unwrap();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn open_history(d: &mut Desk) {
    d.app.runctl.history_open = true;
    d.app.runctl.history = None;
    d.idle();
}

fn listed(d: &Desk) -> Vec<String> {
    let list = d.app.runctl.history.as_ref().unwrap();
    list.iter().map(|r| r.id.clone()).collect()
}

/// The boxes before the runs in the list, top first.
fn ticks(d: &mut Desk) -> Vec<Pos2> {
    let boxes = |n: &egui::accesskit::Node| {
        n.role() == egui::accesskit::Role::CheckBox && n.label().is_some_and(|l| l.contains(':'))
    };
    all_widgets(&mut d.app, &mut d.frame, &d.ctx, boxes)
}

/// Ticked runs go, by two presses, with their steps; the rest stay in the list and on disk.
#[test]
fn ticked_run_records_are_deleted() {
    let mut d = Desk::new();
    let ids = runs(&mut d, 3);
    open_history(&mut d);
    assert_eq!(listed(&d).len(), 3);
    assert_eq!(files().len(), 3, "{:?}", files());
    // Steps beside a record, as a run that is written step by step leaves them.
    let dir = crate::runctl::runs_dir().unwrap();
    let second = listed(&d)[1].clone();
    assert!(ids.contains(&second));
    let steps = crate::runctl::steps_path(&crate::runctl::record_path(&dir, &second));
    std::fs::write(&steps, "{}\n").unwrap();
    let at = ticks(&mut d);
    assert_eq!(at.len(), 3);
    // Nothing ticked: the button does nothing.
    d.named("선택 삭제");
    assert!(d.app.runctl.history_armed.is_none());
    d.click(at[1]);
    assert_eq!(d.app.runctl.history_marked.len(), 1);
    let gone = d.app.runctl.history_marked.iter().next().unwrap().clone();
    assert_eq!(gone, listed(&d)[1]);
    d.app.runctl.history_pick = Some(gone.clone());
    d.named("선택 삭제 (1)");
    assert_eq!(files().len(), 4, "one press asks");
    assert!(d.app.status.contains('1'), "{}", d.app.status);
    d.named("정말 지우기");
    assert_eq!(listed(&d).len(), 2);
    assert!(!listed(&d).contains(&gone));
    assert_eq!(d.app.runctl.history_pick, None);
    let left = files();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(!left.iter().any(|f| f.contains(&gone)), "{left:?}");
    d.idle();
    assert_eq!(d.app.status, "실행 기록 1개를 지웠습니다.");
    // Read again, the list is the same.
    d.named("새로 고침");
    d.idle();
    assert_eq!(listed(&d).len(), 2);
}

/// "Select all" and a tick taken off; ticking after the first press asks again.
#[test]
fn a_changed_choice_asks_again() {
    let mut d = Desk::new();
    runs(&mut d, 3);
    open_history(&mut d);
    d.named("전체 선택");
    assert_eq!(d.app.runctl.history_marked.len(), 3);
    d.named("선택 삭제 (3)");
    let at = ticks(&mut d);
    d.click(at[0]);
    assert_eq!(d.app.runctl.history_marked.len(), 2);
    assert!(d.app.runctl.history_armed.is_none());
    d.named("선택 삭제 (2)");
    assert_eq!(files().len(), 3);
    d.named("정말 지우기");
    assert_eq!(files().len(), 1);
    d.named("전체 선택");
    d.named("선택 해제");
    assert!(d.app.runctl.history_marked.is_empty());
}

/// All of them, the unlisted ones too, but not the run going on; a bill that comes late does
/// not write a deleted record again.
#[test]
fn all_run_records_are_deleted_but_the_one_going_on() {
    let mut d = Desk::new();
    let ids = runs(&mut d, 2);
    let ended = d.app.runctl.finished.clone().unwrap();
    assert_eq!(ended.id, ids[1]);
    // One the list does not hold: from before, kept past the number to keep.
    let dir = crate::runctl::runs_dir().unwrap();
    std::fs::write(crate::runctl::record_path(&dir, "1-1"), "{").unwrap();
    d.app.run_batch();
    // It goes on however slow this machine is: its answer does not come.
    let card = d.app.nodes[0].id;
    let _held = hold_slot(&mut d.app, card);
    let going = d.app.runctl.record.as_ref().unwrap().id.clone();
    d.app.save_run_record_soon();
    open_history(&mut d);
    let had = files();
    assert!(had.iter().any(|f| f.contains(&going)), "{had:?}");
    // Its box cannot be ticked.
    d.named("전체 선택");
    assert!(!d.app.runctl.history_marked.contains(&going));
    d.named("전체 삭제");
    assert_eq!(files(), had, "one press asks");
    d.named("정말 지우기");
    let left = files();
    assert!(
        !left.is_empty() && left.iter().all(|f| f.contains(&going)),
        "{left:?}"
    );
    assert_eq!(listed(&d), std::slice::from_ref(&going));
    assert!(d.app.runctl.finished.is_none());
    assert!(d.app.runctl.record.is_some(), "the run goes on");
    // It ends and is kept as ever.
    answer(&mut d.app, card, JobResult::Text("끝".into()));
    d.app.runctl.history = None;
    d.idle();
    assert_eq!(listed(&d), [going]);
}

/// Not a check: stands in for a second copy of the app until its input closes.
#[test]
#[ignore = "started by the next one"]
fn a_second_copy() {
    let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
}

/// A run a second copy of the app is writing is not deleted either, until that copy ends.
#[test]
fn a_run_of_a_second_copy_is_not_deleted() {
    let me = "app::tests::fresh1227::a_second_copy";
    let mut copy = std::process::Command::new(std::env::current_exe().unwrap())
        .args([me, "--exact", "--ignored"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut d = Desk::new();
    runs(&mut d, 1);
    let mut theirs = d.app.runctl.finished.clone().unwrap();
    theirs.id = "9-9".into();
    theirs.state = crate::runctl::RunState::Running;
    theirs.pid = copy.id();
    let dir = crate::runctl::runs_dir().unwrap();
    let file = crate::runctl::record_path(&dir, &theirs.id);
    std::fs::write(&file, serde_json::to_string(&theirs).unwrap()).unwrap();
    open_history(&mut d);
    assert_eq!(listed(&d).len(), 2);
    d.named("전체 삭제");
    d.named("정말 지우기");
    assert_eq!(listed(&d), ["9-9"]);
    assert_eq!(files(), ["run-9-9.json"]);
    // That copy is gone: its record can go.
    drop(copy.stdin.take());
    copy.wait().unwrap();
    d.named("전체 삭제");
    d.named("정말 지우기");
    assert!(files().is_empty(), "{:?}", files());
}

// ── Lines ──

fn note(d: &mut Desk, text_box: bool, text: &str) -> usize {
    let at = Some([300.0, 200.0]);
    let id = if text_box {
        d.app.add_text_box(at)
    } else {
        d.app.add_note(at)
    };
    let n = d.app.notes.last_mut().unwrap();
    n.text = text.into();
    n.size = [260.0, 160.0];
    d.app.note_focus = None;
    d.idle();
    id
}

fn sides(d: &Desk, count: usize) -> Vec<TextAlign> {
    (0..count).map(|i| d.app.notes[0].style.line(i)).collect()
}

/// Row `i` stands on `side` of a box from `left` to `right`.
#[track_caller]
fn on(p: &Painted, i: usize, side: TextAlign, left: f32, right: f32) {
    let r = p.row(i);
    let off = match side {
        Left => r[0] - left,
        Center => (r[0] + r[1]) / 2.0 - (left + right) / 2.0,
        Right => r[1] - right,
    };
    assert!(off.abs() <= 1.5, "row {i} is {off} off {side:?}: {r:?}");
}

const THREE: &str = "첫 줄\n둘째 줄\n셋째 줄";

/// The bar puts the cursor's line on a side, a selection's lines, and all when all are
/// selected; the words are drawn there and a click finds its letter.
#[test]
fn the_bar_puts_one_line_on_its_side() {
    for text_box in [false, true] {
        let mut d = Desk::new();
        let id = note(&mut d, text_box, THREE);
        // Not typed in, a text box is Markdown: a line at a time.
        let at = if text_box {
            d.painted(|s| s == "둘째 줄")[0].before(0, 1)
        } else {
            d.painted(|s| s == THREE)[0].before(1, 1)
        };
        d.click(at);
        let steps = d.app.undo.len();
        d.named("정렬: 오른쪽");
        assert_eq!(sides(&d, 3), [Left, Right, Left]);
        assert_eq!(d.app.undo.len(), steps + 1);
        let field = egui::Id::unique(("note-text", id));
        assert!(d.ctx.memory(|m| m.has_focus(field)), "typing goes on");
        for bold in [false, true] {
            d.app.notes[0].style.bold = bold;
            d.idle();
            let drawn = d.painted(|s| s == THREE);
            assert_eq!(drawn.len(), if bold { 2 } else { 1 });
            for (i, side) in [Left, Right, Left].into_iter().enumerate() {
                on(&drawn[0], i, side, 310.0, 550.0);
            }
            if bold {
                let nudge = drawn[1].at - drawn[0].at;
                assert!((0.4..2.0).contains(&nudge.x) && nudge.y == 0.0, "{nudge:?}");
            }
        }
        // Between the 둘 and the 째, where that line now is.
        let at = d.painted(|s| s == THREE)[0].before(1, 1);
        assert!(at.x > 480.0);
        d.click(at);
        d.type_in("X");
        assert_eq!(d.app.notes[0].text, "첫 줄\n둘X째 줄\n셋째 줄");
        assert_eq!(sides(&d, 3), [Left, Right, Left]);

        // From there to the last line.
        d.tap(Key::ArrowDown, Modifiers::SHIFT);
        d.named("정렬: 왼쪽");
        assert_eq!(sides(&d, 3), [Left, Left, Left]);
        // They are still selected: another try puts the same lines elsewhere.
        d.named("정렬: 가운데");
        assert_eq!(sides(&d, 3), [Left, Center, Center]);
        d.tap(Key::A, Modifiers::COMMAND);
        d.named("정렬: 오른쪽");
        assert_eq!(d.app.notes[0].style.align, Right);
        assert!(d.app.notes[0].style.lines.is_empty(), "all on one side");
        d.app.undo();
        assert_eq!(sides(&d, 3), [Left, Center, Center]);
    }
}

/// Lines keep their sides as lines are added, joined and taken out above them.
#[test]
fn the_sides_stay_with_their_lines() {
    let mut d = Desk::new();
    note(&mut d, false, THREE);
    d.app.notes[0].style.align_lines([1, 1], 3, Right);
    d.idle();
    let at = d.painted(|s| s == THREE)[0].before(0, 3);
    d.click(at);
    d.tap(Key::Enter, Modifiers::NONE);
    d.type_in("새 줄");
    assert_eq!(d.app.notes[0].text, "첫 줄\n새 줄\n둘째 줄\n셋째 줄");
    assert_eq!(sides(&d, 4), [Left, Left, Right, Left]);
    // In the frame of the key itself no line jumps to another side.
    let p = d.painted(|s| s.contains("새 줄"));
    on(&p[0], 2, Right, 310.0, 550.0);
    // Enter in a line on the right makes two of them.
    let at = p[0].before(2, 2);
    d.click(at);
    d.tap(Key::Enter, Modifiers::NONE);
    assert_eq!(d.app.notes[0].text, "첫 줄\n새 줄\n둘째\n 줄\n셋째 줄");
    assert_eq!(sides(&d, 5), [Left, Left, Right, Right, Left]);
    d.tap(Key::Backspace, Modifiers::NONE);
    assert_eq!(sides(&d, 4), [Left, Left, Right, Left]);
    // Up to the line above and joined to it: that one's side.
    d.tap(Key::Home, Modifiers::NONE);
    d.tap(Key::Backspace, Modifiers::NONE);
    assert_eq!(d.app.notes[0].text, "첫 줄\n새 줄둘째 줄\n셋째 줄");
    assert_eq!(sides(&d, 3), [Left, Left, Left]);
    assert!(d.app.notes[0].style.is_default());
}

#[test]
fn follow_keeps_each_line_on_its_side() {
    let mut style = crate::node::MemoStyle::default();
    style.align_lines([1, 1], 3, Right);
    style.align_lines([2, 2], 3, Center);
    let now = |before: &str, after: &str, count: usize| -> Vec<TextAlign> {
        let mut s = style.clone();
        s.follow(before, after);
        (0..count).map(|i| s.line(i)).collect()
    };
    let abc = "a\nb\nc";
    for (after, want) in [
        ("a\nbx\nc", vec![Left, Right, Center]),
        ("a\nb\nx\nc", vec![Left, Right, Right, Center]),
        ("x\na\nb\nc", vec![Left, Left, Right, Center]),
        ("a\nb\nc\nd\ne", vec![Left, Right, Center, Center, Center]),
        ("b\nc", vec![Right, Center]),
        ("a\nc", vec![Left, Center]),
        ("a", vec![Left]),
        ("", vec![Left]),
        ("a\nb1\nb2\nb3\nc", vec![Left, Right, Right, Right, Center]),
        ("a\nx\ny", vec![Left, Right, Center]),
        ("a\nb", vec![Left, Right]),
    ] {
        assert_eq!(now(abc, after, want.len()), want, "{after:?}");
    }
    // Lines alike: the one taken out is one of them, and nothing panics.
    let mut s = style.clone();
    s.follow("\n\n", "\n");
    s.follow("\n", "\n\n\n\n");
    // On one side again: no list is kept, and a line added is on it.
    let mut s = style.clone();
    s.follow("a\nb", "b");
    assert_eq!((s.align, s.lines.len()), (Right, 0));
}

/// The menu puts the whole on one side again, and shows no side while the lines differ.
#[test]
fn the_menu_puts_every_line_on_one_side() {
    let mut d = Desk::new();
    note(&mut d, true, THREE);
    d.app.notes[0].style.align_lines([1, 1], 3, Right);
    d.idle();
    let head = d.app.note_on_screen(&d.app.notes[0]).1.min + egui::vec2(20.0, 6.0);
    d.click(head);
    right_click(&mut d.app, &mut d.frame, &d.ctx, head);
    d.named("정렬: 가운데");
    assert_eq!(sides(&d, 3), [Center; 3]);
    assert!(d.app.notes[0].style.lines.is_empty());
}

/// A card's memo has no bar: the format window has a row for the line last typed in, and
/// says which. On the card's face the lines stand where they do in the box, empty ones above
/// them left out.
#[test]
fn a_line_of_a_cards_memo_is_put_on_a_side_in_the_window() {
    let mut d = Desk::new();
    let memo = format!("\n{THREE}");
    card_with_memo(&mut d.app, &mut d.frame, &d.ctx, THREE);
    d.app.nodes[0].memo.clone_from(&memo);
    d.idle();
    let card = d.app.nodes[0].id;
    let face = &d.painted(|s| s == THREE)[0];
    let (left, right) = (face.rect().left(), face.clip.right());
    let at = face.before(1, 1);
    // The window opens by the pointer: not over the card.
    let away = egui::Event::PointerMoved(egui::pos2(760.0, 200.0));
    run_frame(&mut d.app, &mut d.frame, &d.ctx, vec![away]);
    d.app.memo_format = Some(MemoTarget::Card(card));
    d.idle();
    assert!(!d.has("2번째 줄: 오른쪽"), "not typed in yet");
    d.click(at);
    d.idle();
    let field = egui::Id::unique(("card-memo-face", card));
    assert!(d.ctx.memory(|m| m.has_focus(field)), "typed in");
    let typed = d.painted(|s| s == memo);
    let at = typed[0].before(2, 1);
    d.click(at);
    d.named("3번째 줄: 오른쪽");
    let style = &d.app.nodes[0].memo_style;
    let sides: Vec<TextAlign> = (0..4).map(|i| style.line(i)).collect();
    assert_eq!(sides, [Left, Left, Right, Left]);
    d.click(egui::pos2(1000.0, 620.0));
    d.idle();
    let face = &d.painted(|s| s == THREE)[0];
    assert_eq!(face.row(0)[0].round(), face.row(2)[0].round());
    assert!((face.row(0)[0] - left).abs() < 1.5);
    assert!(face.row(1)[0] > face.row(0)[1] + 20.0, "on the right");
    assert!(face.row(1)[1] <= right + 0.5);
    // The whole, by the row above.
    d.named("정렬: 가운데");
    let style = &d.app.nodes[0].memo_style;
    assert_eq!((style.align, style.lines.len()), (Center, 0));
}

/// The sides are in the file, a file without them is as before, and one unknown side is the
/// left in its place.
#[test]
fn the_lines_sides_are_saved() {
    use crate::node::CanvasNote;
    let mut d = Desk::new();
    note(&mut d, false, THREE);
    let plain = serde_json::to_string(&d.app.notes[0]).unwrap();
    assert!(!plain.contains("lines"), "{plain}");
    d.app.notes[0].style.align_lines([1, 1], 3, Right);
    let saved = serde_json::to_string(&d.app.notes[0]).unwrap();
    assert!(saved.contains(r#""lines":["left","right"]"#), "{saved}");
    let back: CanvasNote = serde_json::from_str(&saved).unwrap();
    assert_eq!(back, d.app.notes[0]);
    let newer = saved.replace(r#"["left","right"]"#, r#"["justify","right"]"#);
    let back: CanvasNote = serde_json::from_str(&newer).unwrap();
    assert_eq!(back.style.lines, [Left, Right]);
}

/// Wrapped, a line is all on its side; far out the first line is on its own.
#[test]
fn a_wrapped_line_is_on_its_side_all_through() {
    let mut d = Desk::new();
    let long = "가나다 라마바 사아자 차카타 파하가 나다라 마바사 아자차 ".repeat(2);
    let text = format!("제목\n{}\n끝", long.trim_end());
    note(&mut d, true, &text);
    d.app.notes[0].style.align_lines([1, 1], 3, Right);
    d.app.notes[0].style.align_lines([0, 0], 3, Center);
    d.idle();
    // Shown as Markdown, a line at a time.
    let [first, middle, last] = ["제목", long.trim_end(), "끝"].map(|line| {
        let mut all = d.painted(|s| s == line);
        assert_eq!(all.len(), 1, "{line}");
        all.remove(0)
    });
    on(&first, 0, Center, 310.0, 550.0);
    let rows = middle.galley.rows.len();
    assert!(rows > 2);
    for i in 0..rows {
        on(&middle, i, Right, 310.0, 550.0);
    }
    on(&last, 0, Left, 310.0, 550.0);
    // As typed, all of it at once.
    d.app.notes[0].markdown = Some(false);
    d.idle();
    let p = &d.painted(|s| s == text)[0];
    let rows = p.galley.rows.len();
    assert!(rows > 4);
    on(p, 0, Center, 310.0, 550.0);
    for i in 1..rows - 1 {
        on(p, i, Right, 310.0, 550.0);
    }
    on(p, rows - 1, Left, 310.0, 550.0);
    d.app.notes[0].size = [600.0, 300.0];
    d.app.zoom = 0.4;
    d.idle();
    let r = d.app.note_on_screen(&d.app.notes[0]).1;
    let first = &d.painted(|s| s == "제목")[0];
    let pad = 6.0 * crate::node::LAYOUT_ZOOM_FLOOR;
    on(first, 0, Center, r.left() + pad, r.right() - pad);
}
