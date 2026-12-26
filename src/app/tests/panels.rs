//! The side pages and the feature windows (12-19 panels work): scrolls, widths, focus, and
//! what the pages show, through whole frames of the app.
use super::*;
use crate::commands::Cmd;
use crate::menupage::MenuPage;
use crate::rightpage::RightPage;

/// A window this tall for the test; back to normal when dropped.
struct WindowHeight;

impl WindowHeight {
    fn new(h: f32) -> Self {
        SCREEN_H.with(|s| s.set(h));
        Self
    }
}

impl Drop for WindowHeight {
    fn drop(&mut self) {
        SCREEN_H.with(|s| s.set(700.0));
    }
}

/// Whole (unclipped) rects of the widgets named `name` (label or value), front layer first.
fn rects_named(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    name: &str,
) -> Vec<egui::Rect> {
    ctx.enable_accesskit();
    let mut found = Vec::new();
    let _ = crate::theme::test_pass(ctx, frame_input(screen_rect(), vec![]), |ctx| {
        App::update(app, ctx, frame);
        let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
        let widgets: Vec<(egui::Id, egui::Rect)> = ctx.viewport(|v| {
            layers
                .iter()
                .rev()
                .flat_map(|l| v.this_pass.widgets.get_layer(*l))
                .map(|w| (w.id, w.rect))
                .collect()
        });
        found = widgets
            .into_iter()
            .filter(|(id, _)| {
                ctx.accesskit_node_builder(*id, |n| {
                    n.label() == Some(name) || n.value() == Some(name)
                })
                .unwrap_or(false)
            })
            .map(|(_, r)| r)
            .collect();
    });
    ctx.disable_accesskit();
    run_frame(app, frame, ctx, vec![]);
    found
}

/// `n` cards with a few lines of output each, off the visible canvas (their widgets stay
/// out of the pages').
fn cards_with_outputs(app: &mut App, n: usize) {
    for i in 0..n {
        app.add_node(format!("카드 {i}"), "p".to_string(), true);
        let last = app.nodes.len() - 1;
        app.nodes[last].pos = [-6000.0, i as f32 * 400.0];
        app.nodes[last].output = format!("답 {i}\n").repeat(4);
    }
}

/// Wheels at `at` and lets the smooth scroll land.
fn wheel_down(
    app: &mut App,
    frame: &mut eframe::Frame,
    ctx: &egui::Context,
    at: egui::Pos2,
    times: usize,
) {
    for _ in 0..times {
        run_frame(app, frame, ctx, wheel_at(at, -5.0));
    }
    for _ in 0..60 {
        run_frame(app, frame, ctx, vec![egui::Event::PointerMoved(at)]);
    }
}

/// R1: the selected node has a scroll of its own. Picked after the results list was
/// scrolled, its editor opens at the top; let go, the list is where it was.
#[test]
fn the_node_page_and_the_results_list_scroll_apart() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    cards_with_outputs(&mut app, 40);
    settle(&mut app, &mut frame, &ctx);
    let edge = app.central_rect.unwrap()[2];
    wheel_down(
        &mut app,
        &mut frame,
        &ctx,
        egui::pos2(edge + 120.0, 400.0),
        30,
    );
    let first = app.nodes[0].id;
    let rows = |app: &App| {
        app.result_row_rects
            .keys()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = rows(&app);
    assert!(
        !before.is_empty() && !before.contains(&first),
        "the list did not scroll"
    );
    // A card with a long prompt: its editor is taller than the page.
    app.nodes[5].prompt = "줄\n".repeat(100);
    app.selected.insert(app.nodes[5].id);
    for _ in 0..30 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    assert_eq!(app.results_tab, RightPage::Node);
    // Its title field, the first thing on the page.
    let title = in_panel(&mut app, &mut frame, &ctx, "카드 5");
    assert!(
        title.first().is_some_and(|p| p.y > 0.0 && p.y < 200.0),
        "the editor opened scrolled away: {title:?}"
    );
    app.selected.clear();
    for _ in 0..30 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    assert_eq!(app.results_tab, RightPage::Results);
    assert_eq!(rows(&app), before, "the list lost its place");
}

/// L3: each left page keeps its own scroll: the settings page scrolled down left the run
/// page's "run all" out of sight.
#[test]
fn each_left_page_keeps_its_own_scroll() {
    let _short = WindowHeight::new(500.0);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.menu_page = Some(MenuPage::Run);
    settle(&mut app, &mut frame, &ctx);
    let run_all = |app: &mut App, frame: &mut eframe::Frame| {
        any_widget(app, frame, &ctx, |n| n.label() == Some("▶ ON 전체 실행"))
            .expect("run all")
            .y
    };
    let start = run_all(&mut app, &mut frame);
    app.menu_page = Some(MenuPage::Settings);
    settle(&mut app, &mut frame, &ctx);
    let about = |app: &mut App, frame: &mut eframe::Frame| {
        any_widget(app, frame, &ctx, |n| n.label() == Some("정보")).map(|p| p.y)
    };
    let before = about(&mut app, &mut frame);
    wheel_down(&mut app, &mut frame, &ctx, egui::pos2(150.0, 300.0), 20);
    assert_ne!(
        about(&mut app, &mut frame),
        before,
        "the settings page did not scroll"
    );
    app.menu_page = Some(MenuPage::Run);
    settle(&mut app, &mut frame, &ctx);
    let now = run_all(&mut app, &mut frame);
    assert!(
        (now - start).abs() < 1.0,
        "the run page opened scrolled: {start} -> {now}"
    );
}

/// L3: each tab of the settings window keeps its own scroll.
#[test]
fn each_settings_tab_keeps_its_own_scroll() {
    use crate::state::SettingsTab;
    let _short = WindowHeight::new(500.0);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.show_settings = true;
    // The two taller than the window at 500 (web·files, alerts) and a short one.
    let tabs = [
        (SettingsTab::WebFiles, "웹 검색·크롤링"),
        (SettingsTab::Alerts, "결과 알람"),
        (SettingsTab::Model, "언어 모델"),
    ];
    let head = |app: &mut App, frame: &mut eframe::Frame, tab: SettingsTab, name: &str| {
        app.settings_tab = tab;
        settle(app, frame, &ctx);
        rects_named(app, frame, &ctx, name)
            .first()
            .map(|r| r.top())
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let fresh: Vec<f32> = tabs
        .iter()
        .map(|(tab, name)| head(&mut app, &mut frame, *tab, name))
        .collect();
    // The web·files tab scrolled down.
    let win = ctx
        .memory(|m| m.area_rect(egui::Id::unique("modal-settings")))
        .unwrap();
    app.settings_tab = tabs[0].0;
    wheel_down(&mut app, &mut frame, &ctx, win.center(), 20);
    let moved = head(&mut app, &mut frame, tabs[0].0, tabs[0].1);
    assert!(
        moved < fresh[0] - 50.0,
        "it did not scroll: {} -> {moved}",
        fresh[0]
    );
    // Every other tab opens where it was.
    for ((tab, name), was) in tabs.iter().zip(&fresh).skip(1) {
        let now = head(&mut app, &mut frame, *tab, name);
        assert!(
            (now - was).abs() < 1.0,
            "{tab:?} opened scrolled: {was} -> {now}"
        );
    }
}

/// L5: a field focused on one page is not a row on the next. Ctrl+F, a letter, then the
/// "make" page by its key: Enter added a node, the search box's id being that row's.
#[test]
fn a_field_focused_on_one_page_is_no_row_on_the_next() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    settle(&mut app, &mut frame, &ctx);
    app.run_command(Cmd::Find, false);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.menu_page, Some(MenuPage::Node));
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::Text("x".to_string())],
    );
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.search, "x", "the search box had no focus");
    let before = app.nodes.len();
    for page in [MenuPage::Node, MenuPage::Settings] {
        app.run_command(Cmd::Page(page), false);
        settle(&mut app, &mut frame, &ctx);
        let enter = |pressed| key_event(egui::Key::Enter, pressed, egui::Modifiers::NONE);
        run_frame(&mut app, &mut frame, &ctx, vec![enter(true)]);
        run_frame(&mut app, &mut frame, &ctx, vec![enter(false)]);
        settle(&mut app, &mut frame, &ctx);
        assert_eq!(app.nodes.len(), before, "Enter on {page:?} added a node");
        assert!(!app.show_settings, "Enter on {page:?} opened the settings");
    }
}

/// L4: a rail button reached by the keyboard shows it has the focus.
#[test]
fn a_rail_button_with_the_focus_shows_it() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    settle(&mut app, &mut frame, &ctx);
    for (name, left) in [
        (MenuPage::File.label(app.config.lang), true),
        (RightPage::Share.label(app.config.lang), false),
    ] {
        ctx.enable_accesskit();
        let mut target = None;
        let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |c| {
            App::update(&mut app, c, &mut frame);
            let layers = c.memory(|m| m.layer_ids().collect::<Vec<_>>());
            let widgets: Vec<(egui::Id, egui::Rect)> = c.viewport(|v| {
                layers
                    .iter()
                    .flat_map(|l| v.this_pass.widgets.get_layer(*l))
                    .map(|w| (w.id, w.rect))
                    .collect()
            });
            target = widgets.into_iter().find(|(id, r)| {
                let on_rail = if left {
                    r.max.x <= crate::menupage::RAIL_W + 1.0
                } else {
                    r.min.x >= app.right_rail_left - 1.0
                };
                on_rail
                    && c.accesskit_node_builder(*id, |n| {
                        n.role() == egui::accesskit::Role::Tab && n.label() == Some(name)
                    })
                    .unwrap_or(false)
            });
        });
        ctx.disable_accesskit();
        let (id, rect) = target.unwrap_or_else(|| panic!("no {name} on the rail"));
        let rings = |out: &egui::FullOutput| {
            out.shapes
                .iter()
                .filter(|c| {
                    matches!(&c.shape, egui::Shape::Rect(r)
                        if r.stroke.width >= 2.0
                            && r.rect.contains_rect(rect)
                            && r.rect.width() <= rect.width() + 6.0)
                })
                .count()
        };
        let pass = |app: &mut App, frame: &mut eframe::Frame| {
            crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |c| {
                App::update(app, c, frame);
            })
        };
        assert_eq!(
            rings(&pass(&mut app, &mut frame)),
            0,
            "{name} without focus"
        );
        ctx.memory_mut(|m| m.request_focus(id));
        pass(&mut app, &mut frame);
        assert!(
            rings(&pass(&mut app, &mut frame)) >= 1,
            "{name} shows no focus"
        );
        ctx.memory_mut(|m| m.surrender_focus(id));
        settle(&mut app, &mut frame, &ctx);
    }
}

/// L7: a page's title too long for the narrowest page is cut, not run past its edge.
#[test]
fn a_long_page_title_stays_inside_the_page() {
    use crate::i18n::Lang;
    for lang in [Lang::Uz, Lang::De, Lang::Hu] {
        let ctx = egui::Context::default();
        crate::fonts::install_for(&ctx, lang);
        let (mut app, mut frame) = headless_app(&ctx);
        app.config.lang = lang;
        app.results_open = true;
        // A small window: the left page at its least.
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 700.0));
        for page in MenuPage::ALL {
            app.menu_page = Some(page);
            for _ in 0..3 {
                run_frame_with(&mut app, &mut frame, &ctx, frame_input(small, vec![]));
            }
            let edge = app.central_rect.unwrap()[0];
            assert!(
                (edge - crate::menupage::RAIL_W - crate::cards::MENU_NARROWEST).abs() < 1.0,
                "{lang:?}: the page is {} wide",
                edge - crate::menupage::RAIL_W
            );
            let name = page.label(lang);
            ctx.enable_accesskit();
            let mut wide = Vec::new();
            let _ = crate::theme::test_pass(&ctx, frame_input(small, vec![]), |c| {
                App::update(&mut app, c, &mut frame);
                let widgets: Vec<(egui::Id, egui::Rect)> = c.viewport(|v| {
                    v.this_pass
                        .widgets
                        .get_layer(egui::LayerId::background())
                        .map(|w| (w.id, w.rect))
                        .collect()
                });
                for (id, r) in widgets {
                    let titled = c
                        .accesskit_node_builder(id, |n| {
                            n.label() == Some(name) || n.value() == Some(name)
                        })
                        .unwrap_or(false);
                    if titled && r.min.x > crate::menupage::RAIL_W + 1.0 && r.max.x > edge {
                        wide.push(r);
                    }
                }
            });
            ctx.disable_accesskit();
            assert!(
                wide.is_empty(),
                "{lang:?} {name}: past the edge {edge}: {wide:?}"
            );
        }
    }
}

/// L8: a run held by the cost cap is answered at the top of the run page, not below the
/// schedule out of sight.
#[test]
fn a_run_held_by_the_cost_cap_is_asked_in_sight() {
    let _short = WindowHeight::new(500.0);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    let a = paid_node(&mut app, &"긴 프롬프트 ".repeat(2000));
    app.nodes.iter_mut().find(|n| n.id == a).unwrap().pos = [-6000.0, 0.0];
    let est = app.estimate_run(&[a]);
    app.config.budget_usd = est.usd() / 2.0;
    app.run_batch();
    assert!(app.runctl.blocked.is_some());
    app.menu_page = Some(MenuPage::Run);
    settle(&mut app, &mut frame, &ctx);
    let anyway = *rects_named(&mut app, &mut frame, &ctx, "그래도 실행")
        .first()
        .expect("run anyway");
    let status_top = app.central_rect.unwrap()[3];
    assert!(
        anyway.top() > 0.0 && anyway.bottom() <= status_top,
        "out of sight at {anyway:?} (status bar at {status_top})"
    );
    app.runctl.blocked = None;
}

/// L10: a button that opens a window already open behind another brings it forward.
#[test]
fn opening_a_window_open_behind_another_brings_it_forward() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.menu_page = Some(MenuPage::Settings);
    app.show_settings = true;
    settle(&mut app, &mut frame, &ctx);
    app.shortcuts_open = true;
    settle(&mut app, &mut frame, &ctx);
    let order = |ctx: &egui::Context| {
        let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
        let at = |id: &str| layers.iter().position(|l| l.id == egui::Id::unique(id));
        (at("modal-settings"), at("shortcuts-window"))
    };
    let (settings, shortcuts) = order(&ctx);
    assert!(settings < shortcuts, "setup: {settings:?} {shortcuts:?}");
    // Both moved off the left page, as a user would to reach it.
    for id in ["modal-settings", "shortcuts-window"] {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique(id));
        let mut state = egui::AreaState::load(&ctx, layer.id).expect("open");
        state.set_left_top_pos(egui::pos2(480.0, 40.0));
        ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
    }
    settle(&mut app, &mut frame, &ctx);
    // The settings page's row of the tab that is open: nothing changes but the order.
    let rows = rects_named(&mut app, &mut frame, &ctx, "모델·키");
    let row = rows
        .into_iter()
        .find(|r| r.min.x > crate::menupage::RAIL_W && r.max.x < 480.0)
        .expect("the model tab's row on the settings page");
    click_at(&mut app, &mut frame, &ctx, row.center());
    let (settings, shortcuts) = order(&ctx);
    assert!(
        settings > shortcuts,
        "the settings stayed behind: {settings:?} {shortcuts:?}"
    );
}

/// R2: a page squeezed by a small window comes back as wide as it was chosen.
#[test]
fn a_page_squeezed_by_a_small_window_comes_back_as_wide() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    app.menu_page = Some(MenuPage::Run);
    settle(&mut app, &mut frame, &ctx);
    let rail = crate::menupage::RAIL_W;
    let widths = |app: &App| {
        let c = app.central_rect.unwrap();
        (c[0] - rail, app.right_rail_left - c[2])
    };
    let edge = app.central_rect.unwrap()[0];
    drag_pointer(
        &mut app,
        &mut frame,
        &ctx,
        egui::pos2(edge - 2.0, 300.0),
        egui::pos2(rail + 340.0, 300.0),
    );
    let right_edge = app.central_rect.unwrap()[2];
    let target = app.right_rail_left - 420.0;
    drag_pointer(
        &mut app,
        &mut frame,
        &ctx,
        egui::pos2(right_edge + 2.0, 300.0),
        egui::pos2(target, 300.0),
    );
    let chosen = widths(&app);
    assert!(
        (chosen.0 - 340.0).abs() < 1.5 && (chosen.1 - 420.0).abs() < 1.5,
        "setup: {chosen:?}"
    );
    let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 700.0));
    for _ in 0..4 {
        run_frame_with(&mut app, &mut frame, &ctx, frame_input(small, vec![]));
    }
    let squeezed = widths(&app);
    assert!(
        (squeezed.0 - crate::cards::MENU_NARROWEST).abs() < 1.0,
        "{squeezed:?}"
    );
    settle(&mut app, &mut frame, &ctx);
    let back = widths(&app);
    assert!(
        (back.0 - chosen.0).abs() < 1.0 && (back.1 - chosen.1).abs() < 1.0,
        "chosen {chosen:?}, after a small window {back:?}"
    );
}

/// R3: back on the results with one node picked, the list opens at its row; a row F8 asked
/// for while the list was not shown is let go.
#[test]
fn the_results_open_at_the_picked_row_and_forget_an_old_one() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    cards_with_outputs(&mut app, 40);
    let failed = app.nodes[30].id;
    app.nodes[30].output = "[오류] 연결 실패".to_string();
    settle(&mut app, &mut frame, &ctx);
    let first = app.nodes[0].id;
    // F8 picks the failure: the node page opens; let go, the list is as it was.
    app.focus_next_failed();
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.results_tab, RightPage::Node);
    app.selected.clear();
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.results_tab, RightPage::Results);
    assert!(
        app.result_row_rects.contains_key(&first),
        "the list jumped to a row asked for earlier"
    );
    // A node picked, then the results from the rail: its row is in view.
    let picked = app.nodes[35].id;
    app.selected.insert(picked);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.results_tab, RightPage::Node);
    click_right_rail(&mut app, &mut frame, &ctx, RightPage::Results);
    settle(&mut app, &mut frame, &ctx);
    // Its scroll is animated: a few tenths of a second.
    for _ in 0..30 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    assert_eq!(app.results_tab, RightPage::Results);
    assert!(
        app.result_row_rects.contains_key(&picked),
        "the list did not open at the picked row ({failed} failed)"
    );
}

/// R5: rows the "failed" filter hides keep their height, so "all" again does not lay out
/// every row in one frame.
#[test]
fn rows_a_filter_hides_keep_their_height() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    cards_with_outputs(&mut app, 30);
    app.nodes[3].output = "[오류] 연결 실패".to_string();
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.result_heights.len(), 30);
    app.results_filter = crate::cards::ResultsFilter::Failed;
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(
        app.result_heights.len(),
        30,
        "the hidden rows' heights were dropped"
    );
    // A node gone takes its height with it.
    let gone = app.nodes[10].id;
    app.delete_nodes(&[gone]);
    settle(&mut app, &mut frame, &ctx);
    assert!(!app.result_heights.contains_key(&gone));
}

/// R6: the node page opened on the rail with nothing selected stays, with its hint.
#[test]
fn the_node_page_opened_with_nothing_selected_stays() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("a".to_string(), "p".to_string(), true);
    app.results_open = true;
    settle(&mut app, &mut frame, &ctx);
    click_right_rail(&mut app, &mut frame, &ctx, RightPage::Node);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.results_tab, RightPage::Node, "it turned back");
    assert!(
        !in_panel(
            &mut app,
            &mut frame,
            &ctx,
            "캔버스에서 노드를 고르면 여기서 편집합니다"
        )
        .is_empty()
    );
}

/// R7: several selected: no empty box is left under the shared editor.
#[test]
fn several_selected_leave_no_empty_box() {
    // Tall enough for the editor and what is under it.
    let _tall = WindowHeight::new(1500.0);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    cards_with_outputs(&mut app, 2);
    app.selected = app.nodes.iter().map(|n| n.id).collect();
    app.results_tab = RightPage::Node;
    settle(&mut app, &mut frame, &ctx);
    let edge = app.central_rect.unwrap()[2];
    let pal = crate::theme::palette(app.config.theme);
    // The output's box: its own fill and edge.
    let output_box = |shape: &egui::Shape| match shape {
        egui::Shape::Rect(r)
            if r.rect.min.x > edge
                && r.fill == pal.window
                && r.stroke.color == crate::theme::mix(pal.faint, pal.accent, 0.15) =>
        {
            Some(r.rect)
        }
        _ => None,
    };
    let boxes = |app: &mut App, frame: &mut eframe::Frame| {
        let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |c| {
            App::update(app, c, frame);
        });
        out.shapes
            .iter()
            .filter_map(|c| output_box(&c.shape))
            .collect::<Vec<_>>()
    };
    assert!(
        boxes(&mut app, &mut frame).is_empty(),
        "an empty box under the editor"
    );
    // One selected: its output is in the box (what the check looks for is there).
    app.selected = [app.nodes[0].id].into();
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(boxes(&mut app, &mut frame).len(), 1);
}

/// R9: a row out of sight takes the room it took when drawn: each one was a gap taller, and
/// the rows below shifted as they came into view.
#[test]
fn rows_out_of_sight_take_the_room_they_took() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.results_open = true;
    cards_with_outputs(&mut app, 40);
    settle(&mut app, &mut frame, &ctx);
    let edge = app.central_rect.unwrap()[2];
    let at = egui::pos2(edge + 120.0, 400.0);
    wheel_down(&mut app, &mut frame, &ctx, at, 25);
    assert!(!app.result_row_rects.contains_key(&app.nodes[0].id));
    let skipped: Vec<(usize, f32)> = app
        .result_row_rects
        .iter()
        .map(|(id, r)| (*id, r[1]))
        .collect();
    // Every row laid out again: the rows in view must not move.
    app.result_heights.clear();
    run_frame(
        &mut app,
        &mut frame,
        &ctx,
        vec![egui::Event::PointerMoved(at)],
    );
    for (id, y) in skipped {
        if let Some(r) = app.result_row_rects.get(&id) {
            assert!((r[1] - y).abs() < 0.5, "row {id}: {y} -> {}", r[1]);
        }
    }
}

/// R11: an AI answer that comes while the AI page is closed is said on the results page.
#[test]
fn an_ai_answer_is_said_on_the_results_page() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.config.live_ai_web = false;
    app.add_node("a".to_string(), "p".to_string(), true);
    app.nodes[0].output = "결과".to_string();
    app.nodes[0].pos = [-6000.0, 0.0];
    app.results_open = true;
    settle(&mut app, &mut frame, &ctx);
    app.start_live_ai_all(crate::liveai::Kind::Summary);
    live_ai_to_end(&mut app);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.results_tab, RightPage::Results);
    assert_eq!(app.live_ai.answers.len(), 1);
    assert!(
        !in_panel(&mut app, &mut frame, &ctx, "AI 답 1개").is_empty(),
        "the results page says nothing of the answer"
    );
}

/// R4: the window's least size follows the interface size, in points.
#[test]
fn the_least_window_follows_the_interface_size() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.config.ui_scale = 1.6;
    let mut sent = Vec::new();
    for _ in 0..3 {
        let out = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |c| {
            App::update(&mut app, c, &mut frame);
        });
        for (_, viewport) in out.viewport_output {
            for cmd in viewport.commands {
                if let egui::ViewportCommand::MinInnerSize(size) = cmd {
                    sent.push((ctx.zoom_factor(), size));
                }
            }
        }
    }
    // Points, which the 1.6 interface size makes 1.6 times as many pixels.
    assert!(
        sent.iter()
            .any(|(zoom, size)| (*zoom - 1.6).abs() < 0.01 && *size == egui::vec2(800.0, 500.0)),
        "{sent:?}"
    );
}

/// K7: the estimate command opens the run page, where its answer is, and says it.
#[test]
fn the_estimate_command_shows_its_answer() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.add_node("a".to_string(), "p".to_string(), true);
    app.menu_page = None;
    settle(&mut app, &mut frame, &ctx);
    app.run_command(Cmd::Estimate, false);
    settle(&mut app, &mut frame, &ctx);
    assert_eq!(app.menu_page, Some(MenuPage::Run));
    let line = app.runctl.estimate.as_ref().unwrap().line(app.config.lang);
    assert_eq!(app.status, line);
}

/// L12: a window with no scroll of its own scrolls when its content outgrows the screen:
/// many run variables put "add" below the window's edge.
#[test]
fn a_tall_vars_window_scrolls_to_its_buttons() {
    let _short = WindowHeight::new(500.0);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    for i in 0..30 {
        app.vars.push(crate::store::RunVar {
            name: format!("v{i}"),
            value: String::new(),
        });
    }
    app.runctl.vars_open = true;
    settle(&mut app, &mut frame, &ctx);
    let win = ctx
        .memory(|m| m.area_rect(egui::Id::unique("modal-vars")))
        .unwrap();
    assert!(win.bottom() <= 500.5, "{win:?}");
    let mut reached = false;
    for _ in 0..20 {
        let add = rects_named(&mut app, &mut frame, &ctx, "＋ 변수 추가");
        let win = ctx
            .memory(|m| m.area_rect(egui::Id::unique("modal-vars")))
            .unwrap();
        if add.first().is_some_and(|r| win.contains(r.center())) {
            reached = true;
            break;
        }
        wheel_down(&mut app, &mut frame, &ctx, win.center(), 3);
    }
    assert!(reached, "'add' never came into the window");
}

/// L13 (a guard: not reproduced): the version history at 800x500 with the list at its
/// tallest. The shell keeps the window on the screen and the differences' scroll takes the
/// room left, so they end inside the window whatever the old height constant says.
#[test]
fn the_versions_window_fits_a_short_screen() {
    let _short = WindowHeight::new(500.0);
    let ctx = egui::Context::default();
    crate::fonts::install(&ctx);
    let (mut app, mut frame) = headless_app(&ctx);
    // A dozen versions (the list at its tallest), the last of forty cards.
    let doc = app.doc_id();
    let mut version = None;
    for i in 0..40 {
        app.add_node(format!("카드 {i}"), format!("프롬프트 {i}"), true);
        if i % 3 == 0 {
            let v = crate::versions::of(&app.nodes, &app.vars);
            crate::versions::save(&doc, &v).unwrap();
            version = Some(v);
        }
    }
    let version = version.unwrap();
    app.nodes.clear();
    app.versions_open = true;
    app.version_pick = Some(version.hash.clone());
    settle(&mut app, &mut frame, &ctx);
    settle(&mut app, &mut frame, &ctx);
    let id = egui::Id::unique("versions-window");
    let win = ctx.memory(|m| m.area_rect(id)).unwrap();
    let mut views = Vec::new();
    let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), vec![]), |c| {
        App::update(&mut app, c, &mut frame);
        let layer = egui::LayerId::new(egui::Order::Foreground, id);
        views = c.viewport(|v| {
            v.this_pass
                .widgets
                .get_layer(layer)
                .filter(|w| {
                    w.sense.senses_drag()
                        && w.rect.height() >= 30.0
                        && w.rect.left() > win.left() + 6.0
                        && w.rect.right() < win.right() - 6.0
                })
                .map(|w| w.rect)
                .collect::<Vec<_>>()
        });
    });
    let lowest = views.iter().map(|r| r.bottom()).fold(f32::MIN, f32::max);
    assert!(!views.is_empty(), "no scroll views found");
    assert!(
        lowest <= win.bottom() - 13.0,
        "the differences run to {lowest}, the window ends at {}",
        win.bottom()
    );
}

/// R10: the pages as they were left come back at the next start (egui's memory is what
/// eframe keeps): a start always opened "run" with the right page on the results.
#[test]
fn the_side_pages_come_back_as_they_were_left() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    app.menu_page = Some(MenuPage::Settings);
    app.results_open = true;
    app.results_tab = RightPage::Ai;
    settle(&mut app, &mut frame, &ctx);
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let again = App::new(&cc);
    assert_eq!(again.menu_page, Some(MenuPage::Settings));
    assert!(again.results_open);
    assert_eq!(again.results_tab, RightPage::Ai);
    // Folded both: folded again.
    app.menu_page = None;
    app.results_open = false;
    settle(&mut app, &mut frame, &ctx);
    let again = App::new(&cc);
    assert_eq!(again.menu_page, None);
    assert!(!again.results_open);
}

/// L6: the AI window's header at its least width: the view choice and the design toggle
/// were laid out after a title that took the row, and drawn over it in long languages.
#[test]
fn the_ai_window_header_keeps_its_title_clear() {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 380.0));
    for lang in crate::i18n::Lang::ALL {
        let ctx = egui::Context::default();
        crate::fonts::install_for(&ctx, lang);
        let (mut app, mut frame) = headless_app(&ctx);
        app.config.lang = lang;
        let names = [
            t(lang, "AI 분석 결과"),
            t(lang, "디자인 편집"),
            t(lang, "글 보기"),
            t(lang, "표 보기"),
        ];
        let mut rects: Vec<Option<egui::Rect>> = vec![None; names.len()];
        ctx.enable_accesskit();
        for _ in 0..3 {
            let _ = crate::theme::test_pass(&ctx, frame_input(screen, vec![]), |c| {
                // The last pass's (a pass may be laid out again).
                rects.fill(None);
                let pal = crate::theme::palette(app.config.theme);
                c.root_ui(|root| {
                    egui::CentralPanel::default()
                        .frame(crate::gui::os_frame(pal.window))
                        .show(root, |ui| app.render_live_ai_window(c, ui));
                });
                let widgets: Vec<(egui::Id, egui::Rect)> = c.viewport(|v| {
                    v.this_pass
                        .widgets
                        .get_layer(egui::LayerId::background())
                        .map(|w| (w.id, w.rect))
                        .collect()
                });
                for (id, r) in widgets {
                    for (i, name) in names.iter().enumerate() {
                        let hit = c
                            .accesskit_node_builder(id, |n| {
                                n.label() == Some(*name) || n.value() == Some(*name)
                            })
                            .unwrap_or(false);
                        // The header's only: the window's first rows.
                        if hit && r.top() < 110.0 && rects[i].is_none() {
                            rects[i] = Some(r);
                        }
                    }
                }
            });
        }
        let _ = &mut frame;
        let title = rects[0].unwrap_or_else(|| panic!("{lang:?}: no title"));
        for (name, r) in names.iter().zip(&rects).skip(1) {
            let r = r.unwrap_or_else(|| panic!("{lang:?}: no {name}"));
            assert!(
                !r.intersects(title.shrink(0.5))
                    && r.left() >= screen.left()
                    && r.right() <= screen.right(),
                "{lang:?}: {name} {r:?} over the title {title:?}"
            );
        }
    }
}

/// Google's terms: a grounded answer is shown with its Search suggestions, for as long as
/// it is on screen, and a click opens Google's results page at once. Every place an answer
/// is read shows them: outside the answer's own scroll and whatever is cut from it, or right
/// under it where the whole list scrolls. Other answers show none.
#[test]
fn google_suggestions_show_wherever_the_answer_is_read() {
    let _tall = TallWindow::new();
    let url = "https://www.google.com/search?q=a%20b";
    let long = format!(
        "{}\n\nGoogle 검색 제안:\n- 서울 날씨 — {url}\n- 내일 비 — {url}2",
        "긴 답의 한 줄\n".repeat(400)
    );
    type Draw = fn(&mut App, &egui::Context, &mut eframe::Frame);
    let places: [(&str, Draw); 6] = [
        ("results list", |app, ctx, frame| {
            app.results_open = true;
            app.results_tab = RightPage::Results;
            App::update(app, ctx, frame);
        }),
        ("node page", |app, ctx, frame| {
            app.results_open = true;
            app.selected.insert(app.nodes[0].id);
            app.results_tab = RightPage::Node;
            App::update(app, ctx, frame);
        }),
        ("card", |app, ctx, frame| {
            app.results_open = false;
            App::update(app, ctx, frame);
        }),
        ("output window", |app, ctx, _| {
            app.output_window = Some(app.nodes[0].id);
            crate::theme::central(ctx, |ui| app.render_output_window(ctx, ui));
        }),
        ("live results window", |app, ctx, _| {
            crate::theme::central(ctx, |ui| app.render_results_window(ctx, ui));
        }),
        ("AI answer", |app, ctx, _| {
            if app.live_ai.answers.is_empty() {
                let mut a = crate::liveai::tests::answer(Vec::new(), crate::liveai::WebUse::Off);
                a.text = std::mem::take(&mut app.nodes[0].output);
                app.live_ai.answers.push(a);
            }
            crate::theme::central(ctx, |ui| app.render_live_ai_window(ctx, ui));
        }),
    ];
    for (place, draw) in places {
        // In a list the answer scrolls with its chips: one that fits.
        let lists = ["results list", "live results window", "AI answer"];
        let text = if lists.contains(&place) {
            format!("답{}", &long[long.find("\n\nGoogle").unwrap()..])
        } else {
            long.clone()
        };
        for (output, wanted) in [(text, 1), ("- 서울 날씨 — https://evil.example/".into(), 0)]
        {
            let ctx = egui::Context::default();
            let (mut app, mut frame) = headless_app(&ctx);
            settle(&mut app, &mut frame, &ctx);
            app.add_node("카드".to_string(), "p".to_string(), true);
            // Clear of the menu; under the right page only its own row counts, not the card.
            let aside = matches!(place, "results list" | "node page");
            app.nodes[0].pos = [if aside { -6000.0 } else { 320.0 }, 60.0];
            app.nodes[0].output = output;
            let mut chip = Vec::new();
            for _ in 0..4 {
                chip = labels_at(&ctx, "서울 날씨", |ctx| draw(&mut app, ctx, &mut frame));
            }
            // In sight: the card set aside has its own.
            chip.retain(|at| screen_rect().contains(*at));
            assert_eq!(chip.len(), wanted, "{place}");
            let Some(&at) = chip.first() else { continue };
            crate::gui::opened_in_test();
            left_click_in(&ctx, at, |ctx| draw(&mut app, ctx, &mut frame));
            assert_eq!(crate::gui::opened_in_test(), [url], "{place}");
        }
    }
}

/// The rows of every picture and voice engine fit the node page in every language, and the
/// paid ones say what they cost.
#[test]
fn paid_engine_rows_fit_and_show_a_price() {
    use crate::i18n::{Lang, t};
    use crate::node::NodeMode;
    let _tall = TallWindow::new();
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    inspector_on(&mut app, &mut frame, &ctx);
    app.nodes[0].pos = [-6000.0, 0.0];
    for lang in Lang::ALL {
        app.config.lang = lang;
        for (mode, engine) in [
            (NodeMode::Image, "Google Gemini"),
            (NodeMode::Image, "OpenAI"),
            (NodeMode::Audio, "Google Gemini"),
            (NodeMode::Audio, "ElevenLabs"),
        ] {
            app.nodes[0].mode = mode;
            app.nodes[0].image.engine = if engine == "OpenAI" {
                crate::picture::ImageEngine::OpenAi
            } else {
                crate::picture::ImageEngine::Gemini
            };
            app.nodes[0].tts_engine = if engine == "ElevenLabs" {
                crate::speech::TtsEngine::ElevenLabs
            } else {
                crate::speech::TtsEngine::Gemini
            };
            settle(&mut app, &mut frame, &ctx);
            let key = match (mode, engine) {
                (NodeMode::Image, _) => crate::speech_ui::PICTURE_PAID,
                (_, "ElevenLabs") => crate::speech_ui::ELEVEN_PAID,
                _ => crate::speech_ui::VOICE_PAID,
            };
            let usd = match (mode, engine) {
                (NodeMode::Image, "OpenAI") => "$0.0435",
                (NodeMode::Image, _) => "$0.0336",
                (_, "ElevenLabs") => "$0.08",
                _ => "$",
            };
            let text = t(lang, key).replace("{engine}", engine);
            let (head, tail) = text.split_once("{usd}").unwrap();
            let rail = app.right_rail_left;
            let left = app.central_rect.unwrap()[2];
            let whole = labels_containing(&ctx, head, |ctx| App::update(&mut app, ctx, &mut frame));
            assert!(!whole.is_empty(), "{lang:?} {mode:?}: not shown");
            if usd != "$" {
                let said = format!("{head}{usd}{tail}");
                let shown = rects_named(&mut app, &mut frame, &ctx, &said);
                assert!(
                    shown.iter().any(|r| r.left() >= left && r.right() <= rail),
                    "{lang:?} {mode:?}: {shown:?} past {rail}"
                );
            }
            let free = t(lang, crate::speech_ui::ELEVEN_FREE);
            let said = labels_containing(&ctx, free, |ctx| App::update(&mut app, ctx, &mut frame));
            assert_eq!(!said.is_empty(), engine == "ElevenLabs", "{lang:?}");
        }
    }
}

/// The node that sends its text to a service no setting names says so, and the one that
/// sends a recording says whose consent it needs; other modes say neither.
#[test]
fn image_and_transcribe_nodes_say_what_leaves_and_whose_voice() {
    use crate::i18n::{Lang, t};
    use crate::node::NodeMode;
    let _tall = TallWindow::new();
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    inspector_on(&mut app, &mut frame, &ctx);
    for mode in NodeMode::ALL {
        app.nodes[0].mode = mode;
        settle(&mut app, &mut frame, &ctx);
        let said = |app: &mut App, frame: &mut eframe::Frame, part: &str| {
            !labels_containing(&ctx, part, |ctx| App::update(app, ctx, frame)).is_empty()
        };
        assert_eq!(
            said(&mut app, &mut frame, "Pollinations.ai"),
            mode == NodeMode::Image,
            "{mode:?}"
        );
        assert_eq!(
            said(&mut app, &mut frame, "동의를 받은 것만"),
            mode == NodeMode::Transcribe,
            "{mode:?}"
        );
    }
    // Whole in every language: the engine list beside its name pushed the page wider than
    // its place, and the ends of the lines were cut.
    for lang in Lang::ALL {
        app.config.lang = lang;
        for (mode, text) in [
            (NodeMode::Image, crate::speech_ui::SENT_OUT),
            (NodeMode::Transcribe, crate::speech_ui::CONSENT),
        ] {
            app.nodes[0].mode = mode;
            app.nodes[0].pos = [-6000.0, 0.0];
            settle(&mut app, &mut frame, &ctx);
            let shown = rects_named(&mut app, &mut frame, &ctx, t(lang, text));
            let rail = app.right_rail_left;
            assert!(
                shown
                    .iter()
                    .any(|r| r.left() >= app.central_rect.unwrap()[2] && r.right() <= rail),
                "{lang:?} {mode:?}: {shown:?} past {rail}"
            );
        }
    }
}
