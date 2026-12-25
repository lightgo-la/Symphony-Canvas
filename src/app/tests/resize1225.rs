//! 12-25: a card just added while zoomed out is made any size: at any zoom, folded to its
//! title too, and lower than its rows of buttons.
use super::*;
use crate::node::{CardView, MIN_HEIGHT_SCALE, MIN_SCALE};

struct Bench {
    app: App,
    frame: eframe::Frame,
    ctx: egui::Context,
}

impl Bench {
    /// One card added from the menu at `zoom`.
    fn new(zoom: f32, folded: bool, view: CardView) -> Bench {
        let ctx = egui::Context::default();
        let (mut app, mut frame) = headless_app(&ctx);
        app.zoom = zoom;
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        app.add_node_in_view("새 노드".into(), "p".into());
        app.nodes[0].set_view(view);
        app.nodes[0].title_only = folded;
        let mut b = Bench { app, frame, ctx };
        b.frames(5);
        // Room around it for the drags.
        let c = b.app.central_rect.unwrap();
        let r = b.rect();
        b.app.canvas[0] += c[0] + 150.0 - r[0];
        b.app.canvas[1] += c[1] + 60.0 - r[1];
        b.frames(3);
        b
    }

    fn events(&mut self, events: Vec<egui::Event>) {
        run_frame(&mut self.app, &mut self.frame, &self.ctx, events);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.events(vec![]);
        }
    }

    fn rect(&self) -> [f32; 4] {
        self.app.nodes[0].last_rect.unwrap()
    }

    fn size(&self) -> [f32; 2] {
        let r = self.rect();
        [r[2] - r[0], r[3] - r[1]]
    }

    fn drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
        for _ in 0..2 {
            self.events(vec![egui::Event::PointerMoved(from)]);
        }
        self.events(vec![left_button(from, true)]);
        for i in 1..=6 {
            let p = from + by * (i as f32 / 6.0);
            self.events(vec![egui::Event::PointerMoved(p)]);
        }
        self.frames(12);
        self.events(vec![left_button(from + by, false)]);
        self.frames(3);
    }

    /// Where the lower right corner is grabbed: the knob of a card too small for one.
    fn corner(&self) -> egui::Pos2 {
        let r = self.rect();
        crate::cards::tile_knob(r)
            .filter(|_| self.app.zoom < crate::node::LAYOUT_ZOOM_FLOOR)
            .map_or(egui::pos2(r[2] - 1.5, r[3] - 1.5), |k| k.center())
    }
}

const ZOOMS: [f32; 8] = [1.0, 0.5, 0.39, 0.2, 0.1, 0.05, 0.02, 0.005];

/// The corner of a new card goes where it is dragged, whatever the zoom, and the card stays
/// where it is; one undo takes it back.
#[test]
fn a_new_card_is_resized_at_any_zoom() {
    for zoom in ZOOMS {
        for folded in [false, true] {
            let mut b = Bench::new(zoom, folded, CardView::Whole);
            let (r, was) = (b.rect(), b.size());
            let from = b.corner();
            b.drag(from, egui::vec2(60.0, 45.0));
            let (now, size) = (b.rect(), b.size());
            let case = format!("zoom {zoom} folded {folded}: {r:?} -> {now:?}");
            assert_eq!(b.app.linking, None, "{case}: a link");
            assert!((now[0] - r[0]).abs() < 0.6, "{case}: moved");
            assert!((now[1] - r[1]).abs() < 0.6, "{case}: moved");
            assert!((size[0] - was[0] - 60.0).abs() < 3.0, "{case}: width");
            assert!((size[1] - was[1] - 45.0).abs() < 4.0, "{case}: height");
            b.app.undo();
            b.frames(4);
            let n = &b.app.nodes[0];
            let scales = (n.width_scale, n.height_scale, n.fold_scale);
            assert_eq!(scales, (1.0, 1.0, 1.0), "{case}: undo");
        }
    }
}

/// The lower edge goes up past the card's own rows: all of it shrinks. And down again.
#[test]
fn a_card_is_made_lower_than_its_rows() {
    for zoom in [1.0, 0.39, 0.2] {
        for view in [CardView::Whole, CardView::Prompt, CardView::Picture] {
            let mut b = Bench::new(zoom, false, view);
            let was = b.size();
            let r = b.rect();
            let from = egui::pos2(r[0] + 20.0, r[3] - 1.5);
            b.drag(from, egui::vec2(0.0, -was[1] * 0.7));
            let low = b.size();
            let case = format!("zoom {zoom} {view:?}: {was:?} -> {low:?}");
            // To the nearest step of its text sizes.
            assert!((low[1] - was[1] * 0.3).abs() < 7.0, "{case}");
            assert!((low[0] - was[0]).abs() < 2.0, "{case}: width");
            b.drag(b.corner(), egui::vec2(0.0, was[1] * 0.7));
            let back = b.size();
            assert!((back[1] - was[1]).abs() < 5.0, "{case} -> {back:?}");
        }
    }
}

/// The folded card's height is its own: opened, the card is as high as it was, and folded
/// again it has its height back. A double click takes it back to the standard.
#[test]
fn a_folded_cards_height_is_kept_apart() {
    let mut b = Bench::new(1.0, true, CardView::Whole);
    let from = b.corner();
    b.drag(from, egui::vec2(0.0, 80.0));
    let folded = b.size()[1];
    assert!(folded > 120.0, "{folded}");
    b.app.nodes[0].title_only = false;
    b.frames(4);
    assert_eq!(b.app.nodes[0].height_scale, 1.0);
    let open = b.size()[1];
    assert!((300.0..500.0).contains(&open), "{open}");
    // Saved, read back and folded again.
    let text = b.app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(back.nodes[0].fold_scale, b.app.nodes[0].fold_scale);
    b.app.nodes[0].title_only = true;
    b.frames(4);
    assert!((b.size()[1] - folded).abs() < 2.0);
    let at = b.corner();
    b.events(vec![egui::Event::PointerMoved(at)]);
    b.events(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        b.events(vec![left_button(at, pressed)]);
    }
    b.frames(3);
    assert_eq!(b.app.nodes[0].fold_scale, 1.0);
    assert!(b.size()[1] < 60.0);
}

/// A tile made lower or higher zoomed out is about as high when it is laid out.
#[test]
fn a_tiles_height_holds_when_zoomed_in() {
    for by in [-60.0, 50.0] {
        for folded in [false, true] {
            if folded && by < 0.0 {
                continue;
            }
            let mut b = Bench::new(0.3, folded, CardView::Whole);
            let r = b.rect();
            b.drag(b.corner(), egui::vec2(0.0, by));
            let tile = b.app.nodes[0].estimated_size()[1];
            b.app.zoom = 1.0;
            b.app.go_to(1);
            b.frames(4);
            let card = b.app.nodes[0].size.unwrap()[1];
            let off = (card - tile).abs() / tile;
            assert!(off < 0.2, "{by} {folded} {r:?}: tile {tile}, card {card}");
        }
    }
}

/// The knob of a speck is there for the one card selected only, and a press on it starts no
/// link though the port reaches over it. The speck itself still moves.
#[test]
fn a_speck_has_a_knob_and_still_moves() {
    let mut b = Bench::new(0.02, false, CardView::Whole);
    assert_eq!(b.app.selected.len(), 1, "a card added zoomed out is picked");
    let knob = b.corner();
    assert!(b.app.port_press_target(knob).is_none());
    let r = b.rect();
    b.app.selected.clear();
    b.frames(2);
    assert!(
        b.app.port_press_target(knob).is_some(),
        "setup: no port there"
    );
    let pos = b.app.nodes[0].pos;
    let middle = egui::pos2((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    b.drag(middle, egui::vec2(30.0, 20.0));
    let n = &b.app.nodes[0];
    assert!(n.pos[0] > pos[0] + 500.0, "{pos:?} -> {:?}", n.pos);
    assert_eq!((n.width_scale, n.height_scale), (1.0, 1.0));
}

/// The least height is still a card that can be made larger, and its scales stay in range.
#[test]
fn a_card_pulled_far_past_nothing_comes_back() {
    for zoom in [1.0, 0.39, 0.1] {
        let mut b = Bench::new(zoom, false, CardView::Whole);
        let was = b.size();
        b.drag(b.corner(), egui::vec2(-was[0] * 3.0, -was[1] * 3.0));
        let n = &b.app.nodes[0];
        assert!(n.width_scale >= MIN_SCALE && n.height_scale >= MIN_HEIGHT_SCALE);
        let least = b.size();
        assert!(
            least[1] < was[1] * 0.2 + 4.0,
            "{zoom}: {was:?} -> {least:?}"
        );
        b.app.selected = [1].into();
        b.frames(2);
        b.drag(b.corner(), egui::vec2(80.0, 90.0));
        let back = b.size();
        assert!(
            back[0] > least[0] + 70.0 && back[1] > least[1] + 80.0,
            "{zoom}: {least:?} -> {back:?}"
        );
    }
}

/// Held still, the card is still: its size settles instead of going to and fro.
#[test]
fn a_held_edge_settles() {
    let mut bad = Vec::new();
    for zoom in [0.5, 0.8, 1.0, 1.3] {
        for part in [0.9, 0.8, 0.6, 0.45, 0.3, 0.2] {
            let mut b = Bench::new(zoom, false, CardView::Whole);
            let was = b.size();
            let r = b.rect();
            let from = egui::pos2(r[0] + 20.0, r[3] - 1.5);
            b.events(vec![egui::Event::PointerMoved(from)]);
            b.events(vec![left_button(from, true)]);
            let to = from - egui::vec2(0.0, was[1] * (1.0 - part));
            b.events(vec![egui::Event::PointerMoved(to)]);
            b.frames(14);
            let mut seen = Vec::new();
            for _ in 0..6 {
                b.frames(1);
                seen.push(b.size()[1]);
            }
            let off = seen[5] - was[1] * part;
            if seen.iter().any(|h| (h - seen[0]).abs() > 0.1) || off.abs() > 7.0 {
                bad.push(format!("zoom {zoom} to {part}: off {off:.1}, {seen:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
