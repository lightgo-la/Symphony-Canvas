//! QC and QA, 10,000 each, for what came after 12-20: web video nodes, the side text sits on,
//! cards that start simple, the desktop widget, F5 to F9, marks in files and sharing links.
use super::*;
use crate::commands::Cmd;
use crate::memofont::MemoTarget;
use crate::node::{NodeMode, TextAlign};
use crate::qc::{Rng, app_fails, base, item_fails, test_app};
use crate::store::Provider;
use crate::webvideo::{self, Site};

const WORDS: [&str; 9] = [
    "가운데",
    "",
    "a",
    "긴 글을 여러 줄로 넘겨 봅니다 그리고 또 씁니다",
    "두 줄\n셋째",
    "🎨 emoji",
    "  앞뒤  ",
    "<b>&\"'</b>",
    "https://example.test/x",
];

fn id11(rng: &mut Rng) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    (0..11).map(|_| *rng.pick(ABC) as char).collect()
}

/// A link, the site it leads to and the second it starts at.
fn video_link(rng: &mut Rng) -> (String, Option<Site>, Option<u32>) {
    let id = id11(rng);
    let n = 1 + rng.below(900_000_000);
    let secs = 1 + rng.below(9000) as u32;
    let (at, want) = match rng.below(5) {
        0 => (format!("{secs}"), Some(secs)),
        1 => (format!("{secs}s"), Some(secs)),
        2 => {
            let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
            (format!("{h}h{m}m{s}s"), Some(secs))
        }
        _ => (String::new(), None),
    };
    let with = |url: String, name: &str| {
        if at.is_empty() {
            url
        } else {
            let join = if url.contains('?') { '&' } else { '?' };
            format!("{url}{join}{name}={at}")
        }
    };
    let tube = Some(Site::YouTube(id.clone()));
    let host = *rng.pick(&[
        "www.youtube.com",
        "youtube.com",
        "m.youtube.com",
        "music.youtube.com",
    ]);
    match rng.below(13) {
        0 => (
            with(format!("https://{host}/watch?v={id}"), "t"),
            tube,
            want,
        ),
        1 => (with(format!("https://youtu.be/{id}"), "t"), tube, want),
        2 => (
            with(format!("https://{host}/watch?list=PL1&v={id}&index=2"), "t"),
            tube,
            want,
        ),
        3 => (with(format!("https://{host}/shorts/{id}"), "t"), tube, want),
        4 => (
            with(format!("https://{host}/embed/{id}"), "start"),
            tube,
            want,
        ),
        5 => (
            with(format!("https://{host}/live/{id}?si=abc"), "t"),
            tube,
            want,
        ),
        6 => (with(format!("youtu.be/{id}?si=x"), "t"), tube, want),
        7 => (
            format!("https://vimeo.com/{n}"),
            Some(Site::Vimeo(n.to_string(), None)),
            None,
        ),
        8 => (
            format!("https://vimeo.com/{n}/ab12cd34ef"),
            Some(Site::Vimeo(n.to_string(), Some("ab12cd34ef".into()))),
            None,
        ),
        9 => (
            format!(
                "https://vimeo.com/showcase/{}/video/{n}",
                1 + rng.below(9_000_000)
            ),
            Some(Site::Vimeo(n.to_string(), None)),
            None,
        ),
        10 => (
            "https://www.ted.com/talks/some_talk".into(),
            Some(Site::Ted("some_talk".into())),
            None,
        ),
        11 => (
            format!("https://files.test/a%20b/{n}.mp4"),
            Some(Site::File),
            None,
        ),
        _ => (
            (*rng.pick(&[
                "javascript:alert(1)",
                "file:///C:/Windows/a.mp4",
                "data:text/html,x",
                "ftp://a.test/a.mp4",
                "https://user:pw@youtu.be/aqz-KE-bpKQ",
                "그냥 글",
                "",
                "http://",
                "about:blank",
            ]))
            .to_string(),
            None,
            None,
        ),
    }
}

/// Nothing goes out: every remote AI answers on a port nobody listens to.
fn quiet(app: &mut App) {
    no_network(app);
    app.config.provider = Provider::Mock;
}

/// The cards, notes and groups as they would be saved.
fn canvas_of(app: &App) -> serde_json::Value {
    let doc = app.snapshot();
    let v: serde_json::Value = serde_json::from_str(&doc.to_json().unwrap()).unwrap();
    serde_json::json!({"nodes": v["nodes"], "notes": v["notes"], "groups": v["groups"]})
}

fn differs(a: &serde_json::Value, b: &serde_json::Value) -> String {
    let (x, y) = (
        serde_json::to_string_pretty(a).unwrap(),
        serde_json::to_string_pretty(b).unwrap(),
    );
    let one = x.lines().zip(y.lines()).find(|(p, q)| p != q);
    format!(
        "{:?} (lines {} / {})",
        one,
        x.lines().count(),
        y.lines().count()
    )
}

fn new_fails(tag: &str, app: &App) -> Vec<String> {
    let mut out = Vec::new();
    let has = |id: &usize| app.nodes.iter().any(|n| n.id == *id);
    if !app.selected.iter().all(has) {
        out.push(format!("{tag}: a card that is gone is selected"));
    }
    if !app.pending.keys().all(has) {
        out.push(format!("{tag}: a card that is gone is running"));
    }
    if app.widget_card().is_some_and(|id| !has(&id)) {
        out.push(format!("{tag}: the widget runs a card that is gone"));
    }
    for n in app.nodes.iter().filter(|n| n.mode == NodeMode::WebVideo) {
        if let (Some(s), Some(e)) = n.video.part()
            && s >= e
        {
            out.push(format!("{tag}: node {} part {s}..{e}", n.id));
        }
    }
    out
}

fn report(name: &str, fails: Vec<String>) {
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for f in &fails {
        let k = f.split_once(": ").map_or(f.as_str(), |(_, k)| k);
        *kinds
            .entry(k.chars().filter(|c| !c.is_ascii_digit()).take(46).collect())
            .or_default() += 1;
    }
    let some = fails
        .iter()
        .take(18)
        .map(|f| f.chars().take(420).collect::<String>());
    let some = some.collect::<Vec<_>>().join("\n");
    assert!(
        fails.is_empty(),
        "{name}: {} failures {kinds:#?}\n{some}",
        fails.len()
    );
}

/// Random operations on a live app: 2,000 each time, more with `QC_STEPS` (all 10,000 are
/// minutes of work in a debug build).
#[test]
fn qc_new_features_random_ops() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = test_app(&ctx);
    quiet(&mut app);
    let mut rng = Rng::new(0x1227 ^ base());
    let (mut fails, mut seen, mut checked) = (Vec::new(), [0usize; 18], 0);
    let steps = std::env::var("QC_STEPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2_000);
    let mut took = [Duration::ZERO; 22];
    for step in 0..steps {
        let tag = format!("new step {step}");
        let began = std::time::Instant::now();
        let before = canvas_of(&app);
        let ids: Vec<usize> = app.nodes.iter().map(|n| n.id).collect();
        let one = (!ids.is_empty()).then(|| ids[rng.below(ids.len())]);
        let pos = [rng.f(-300.0, 1200.0), rng.f(-200.0, 800.0)];
        let kind = rng.below(18);
        let mut undoable = false;
        match (kind, one) {
            (0 | 1, _) => {
                let (url, ..) = video_link(&mut rng);
                let id = app.add_video_node(&url, rng.coin().then_some(pos));
                let n = app.nodes.iter().find(|n| n.id == id).unwrap();
                if n.video.start != webvideo::link(&url).and_then(|l| l.at) {
                    fails.push(format!("{tag}: {url} starts at {:?}", n.video.start));
                }
                undoable = true;
            }
            (2, _) => {
                let empty = app.nodes.is_empty();
                app.config.new_simple = rng.below(4) > 0;
                let simple = app.config.new_simple;
                let titles: Vec<String> = app.nodes.iter().map(|n| n.title.clone()).collect();
                app.run_command(Cmd::NewNode, true);
                let n = app.nodes.last().unwrap();
                if n.prompt_only != simple {
                    fails.push(format!("{tag}: simple {simple}, made {}", n.prompt_only));
                }
                if titles.contains(&n.title) {
                    fails.push(format!("{tag}: a second {:?}", n.title));
                }
                let first = crate::i18n::t(app.config.lang, "프롬프트 {}").replace("{}", "1");
                if empty && n.title != first {
                    fails.push(format!("{tag}: the first card is {:?}", n.title));
                }
                undoable = true;
            }
            (3, _) => {
                app.add_note(Some(pos));
                if let Some(n) = app.notes.last_mut() {
                    n.text = (*rng.pick(&WORDS)).to_string();
                }
            }
            (4, _) if !app.notes.is_empty() => {
                let i = rng.below(app.notes.len());
                let target = MemoTarget::Note(app.notes[i].id);
                let mut style = app.notes[i].style.clone();
                style.align = *rng.pick(&[TextAlign::Left, TextAlign::Center, TextAlign::Right]);
                style.bold = rng.coin();
                app.apply_memo_style(&ctx, target, style);
                undoable = true;
            }
            (5, Some(id)) => {
                let mut style = app
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .unwrap()
                    .memo_style
                    .clone();
                style.align = *rng.pick(&[TextAlign::Left, TextAlign::Center, TextAlign::Right]);
                app.apply_memo_style(&ctx, MemoTarget::Card(id), style);
                undoable = true;
            }
            (6, _) => app.undo(),
            (7, _) => app.redo(),
            (8, Some(id)) => {
                app.delete_node(id);
                undoable = true;
            }
            (9, _) if rng.below(6) == 0 => {
                app.delete_nodes(&ids);
                undoable = !ids.is_empty();
            }
            (10, _) => {
                let back = crate::store::StoredDoc::from_json(&app.snapshot().to_json().unwrap());
                app.apply_doc(back.unwrap());
                let now = canvas_of(&app);
                if now != before {
                    fails.push(format!(
                        "{tag}: saved and opened: {}",
                        differs(&before, &now)
                    ));
                }
            }
            (11, Some(id)) => {
                app.clone_nodes(&[id]);
                let (a, b) = (
                    app.nodes.iter().find(|n| n.id == id).unwrap(),
                    app.nodes.last().unwrap(),
                );
                if a.video != b.video || a.memo_style != b.memo_style || a.mode != b.mode {
                    fails.push(format!("{tag}: the copy of {id} is not like it"));
                }
                undoable = true;
            }
            (12, Some(id)) => {
                app.selected = [id].into_iter().collect();
                app.run_command(Cmd::Simple, true);
                undoable = true;
            }
            (13, _) => {
                app.run_command(Cmd::Widget, true);
                app.widget.card = one.map(|id| (app.extras.doc_id.clone(), id));
            }
            (14, one) => {
                // The widget asks, or runs its card, on the demo AI.
                app.config.widget.provider = Some(Provider::Mock);
                app.widget.card = one
                    .filter(|_| rng.coin())
                    .map(|id| (app.extras.doc_id.clone(), id));
                app.widget.draft = (*rng.pick(&WORDS)).to_string();
                app.run_widget();
                if rng.below(4) == 0 {
                    app.stop_widget();
                }
            }
            (15, Some(_)) if rng.coin() => {
                app.run_command(
                    if rng.coin() {
                        Cmd::RunAll
                    } else {
                        Cmd::RunSelected
                    },
                    true,
                );
            }
            (16, Some(id)) => {
                if let Some(n) = app.nodes.iter_mut().find(|n| n.id == id) {
                    n.video.start = rng.coin().then(|| rng.below(400) as u32);
                    n.video.end = rng.coin().then(|| rng.below(400) as u32);
                    n.video.script = (*rng.pick(&WORDS)).to_string();
                    n.memo = (*rng.pick(&WORDS)).to_string();
                }
                let video = app
                    .nodes
                    .iter()
                    .any(|n| n.id == id && n.mode == NodeMode::WebVideo);
                if video && rng.coin() {
                    app.add_video_question(id);
                }
            }
            _ => {
                app.zoom = *rng.pick(&[0.15_f32, 0.3, 0.5, 1.0, 1.7, 3.0]);
                app.canvas = [rng.f(-800.0, 800.0), rng.f(-600.0, 600.0)];
                app.config.lang = *rng.pick(&crate::i18n::Lang::ALL);
            }
        }
        seen[kind] += 1;
        took[kind] += began.elapsed();
        let began = std::time::Instant::now();
        let after = canvas_of(&app);
        if undoable && app.pending.is_empty() && after != before {
            app.undo();
            let back = canvas_of(&app);
            if back != before {
                fails.push(format!(
                    "{tag}: undo of kind {kind}: {}",
                    differs(&before, &back)
                ));
            }
            app.redo();
            let again = canvas_of(&app);
            if again != after {
                fails.push(format!(
                    "{tag}: redo of kind {kind}: {}",
                    differs(&after, &again)
                ));
            }
            checked += 1;
        }
        took[18] += began.elapsed();
        let began = std::time::Instant::now();
        while app.notes.len() > 8 {
            let id = app.notes[0].id;
            app.delete_note(id);
        }
        if app.nodes.len() > 14 {
            let ids: Vec<usize> = app.nodes.iter().take(6).map(|n| n.id).collect();
            app.delete_nodes(&ids);
        }
        took[19] += began.elapsed();
        let began = std::time::Instant::now();
        if step % 15 == 14 {
            run_frame(&mut app, &mut frame, &ctx, vec![]);
            took[20] += began.elapsed();
        } else {
            app.poll_jobs();
            app.poll_widget();
            took[21] += began.elapsed();
        }
        fails.extend(app_fails(&tag, &app));
        fails.extend(item_fails(&tag, &app));
        fails.extend(new_fails(&tag, &app));
        if fails.len() > 200 {
            break;
        }
    }
    // Everything started ends.
    let start = std::time::Instant::now();
    while (!app.pending.is_empty() || app.widget_asks()) && start.elapsed().as_secs() < 60 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    if !app.pending.is_empty() || app.widget_asks() {
        fails.push(format!(
            "end: still running {:?}",
            app.pending.keys().collect::<Vec<_>>()
        ));
    }
    eprintln!("QCSTAT new ops {seen:?} undo+redo checked {checked}");
    eprintln!("QCTIME {:?}", took.map(|t| t.as_millis()));
    report("new features", fails);
}

/// One session of random input, the new keys, nodes and windows among it.
fn session(seed: u64, frames: usize) -> (Vec<String>, [usize; 6]) {
    let mut rng = Rng::new(seed ^ 0xF5F9);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = test_app(&ctx);
    quiet(&mut app);
    let size = *rng.pick(&[[1100.0_f32, 700.0], [800.0, 500.0], [1600.0, 1000.0]]);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
    for i in 0..3 {
        app.add_node(format!("카드 {i}"), "프롬프트".to_string(), true);
    }
    let (url, ..) = video_link(&mut rng);
    app.add_video_node(&url, Some([420.0, 80.0]));
    app.add_text_box(Some([60.0, 420.0]));
    app.add_note(None);
    if rng.coin() {
        app.run_command(Cmd::Widget, true);
    }
    let (mut fails, mut seen) = (Vec::new(), [0usize; 6]);
    let mut at = egui::pos2(500.0, 300.0);
    let mut held: Option<(egui::PointerButton, usize)> = None;
    let press = |at, button, pressed, modifiers| egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers,
    };
    for f in 0..frames {
        let mut events = Vec::new();
        let mods = *rng.pick(&[
            egui::Modifiers::NONE,
            egui::Modifiers::NONE,
            egui::Modifiers::NONE,
            egui::Modifiers::CTRL,
            egui::Modifiers::SHIFT,
        ]);
        if let Some((b, left)) = held {
            at += egui::vec2(rng.f(-40.0, 40.0), rng.f(-30.0, 30.0));
            events.push(egui::Event::PointerMoved(at));
            held = (left > 0).then(|| (b, left - 1));
            if left == 0 {
                events.push(press(at, b, false, egui::Modifiers::NONE));
            }
        } else {
            match rng.below(100) {
                n @ 0..=44 => {
                    // At a card or a note as often as anywhere.
                    let z = app.zoom;
                    let spot = |p: [f32; 2], w: f32, h: f32| {
                        egui::pos2(
                            app.canvas[0] + (p[0] + w) * z,
                            app.canvas[1] + (p[1] + h) * z,
                        )
                    };
                    at = match rng.below(3) {
                        0 if !app.nodes.is_empty() => {
                            let p = app.nodes[rng.below(app.nodes.len())].pos;
                            spot(p, rng.f(0.0, 330.0), rng.f(0.0, 260.0))
                        }
                        1 if !app.notes.is_empty() => {
                            let n = &app.notes[rng.below(app.notes.len())];
                            spot(n.pos, rng.f(0.0, n.size[0]), rng.f(0.0, n.size[1]))
                        }
                        _ => egui::pos2(rng.f(0.0, size[0]), rng.f(0.0, size[1])),
                    };
                    events.push(egui::Event::PointerMoved(at));
                    let b = match n {
                        0..=24 => egui::PointerButton::Primary,
                        25..=33 => egui::PointerButton::Secondary,
                        34..=36 => egui::PointerButton::Middle,
                        _ => egui::PointerButton::Primary,
                    };
                    events.push(press(at, b, true, mods));
                    if n < 34 {
                        events.push(press(at, b, false, mods));
                    } else {
                        held = Some((b, 1 + rng.below(5)));
                    }
                }
                45..=68 => {
                    use egui::Key as K;
                    let key = *rng.pick(&[
                        K::F5,
                        K::F6,
                        K::F7,
                        K::F7,
                        K::F9,
                        K::F9,
                        K::F2,
                        K::Escape,
                        K::Enter,
                        K::Tab,
                        K::Z,
                        K::Y,
                        K::S,
                        K::E,
                        K::D,
                        K::A,
                        K::J,
                        K::Delete,
                        K::Backspace,
                        K::ArrowDown,
                        K::N,
                    ]);
                    if matches!(key, K::F5 | K::F6 | K::Enter) {
                        // Only what stays in this process is run.
                        for n in &mut app.nodes {
                            if !matches!(n.mode, NodeMode::Normal | NodeMode::WebVideo) {
                                n.mode = NodeMode::Normal;
                            }
                        }
                        quiet(&mut app);
                        seen[0] += 1;
                    }
                    events.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    });
                }
                69..=80 => {
                    let text =
                        *rng.pick(&["가", "a", "1:30", " ", "https://youtu.be/aqz-KE-bpKQ", "\n"]);
                    events.push(if rng.coin() {
                        egui::Event::Text(text.into())
                    } else {
                        egui::Event::Paste(text.into())
                    });
                }
                81..=86 => events.push(egui::Event::Ime(egui::ImeEvent::Preedit {
                    text: (*rng.pick(&["ㅎ", "하", "한", ""])).into(),
                    active_range_chars: None,
                })),
                87..=90 => events.push(egui::Event::Ime(egui::ImeEvent::Commit("한".into()))),
                _ => match rng.below(9) {
                    0 => app.undo(),
                    1 => app.redo(),
                    2 => {
                        let (url, ..) = video_link(&mut rng);
                        app.add_video_node(&url, None);
                    }
                    3 => app.zoom = *rng.pick(&[0.15_f32, 0.3, 0.5, 1.0, 1.7]),
                    4 => app.config.lang = *rng.pick(&crate::i18n::Lang::ALL),
                    5 if !app.notes.is_empty() => {
                        let i = rng.below(app.notes.len());
                        app.notes[i].style.align =
                            *rng.pick(&[TextAlign::Center, TextAlign::Right]);
                    }
                    6 => app.results_open = !app.results_open,
                    7 if !app.nodes.is_empty() => {
                        let id = app.nodes[rng.below(app.nodes.len())].id;
                        app.widget.card = Some((app.extras.doc_id.clone(), id));
                    }
                    _ => app.widget.card = None,
                },
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let _ = crate::theme::test_pass(&ctx, input, |ctx| App::update(&mut app, ctx, &mut frame));
        seen[1] += usize::from(app.config.widget.open);
        seen[2] += usize::from(app.widget_card().is_some());
        seen[3] += usize::from(!app.pending.is_empty());
        seen[4] += usize::from(ctx.memory(|m| m.focused()).is_some());
        seen[5] += app
            .nodes
            .iter()
            .filter(|n| n.mode == NodeMode::WebVideo)
            .count()
            .min(1);
        let tag = format!("new ui seed {seed} frame {f}");
        fails.extend(app_fails(&tag, &app));
        fails.extend(item_fails(&tag, &app));
        fails.extend(new_fails(&tag, &app));
        if app.nodes.len() > 25 {
            let ids: Vec<usize> = app.nodes.iter().take(15).map(|n| n.id).collect();
            app.delete_nodes(&ids);
        }
        if fails.len() > 20 {
            break;
        }
    }
    (fails, seen)
}

/// 10,000 frames of it over 20 sessions.
#[test]
fn qc_new_ui_ten_thousand_frames() {
    let mut fails = Vec::new();
    let mut all = [0usize; 6];
    std::thread::scope(|s| {
        let lane = |lane: u64| {
            let (mut fails, mut all) = (Vec::new(), [0usize; 6]);
            for seed in (base() + lane..base() + 20).step_by(5) {
                let one = std::panic::catch_unwind(|| session(seed, 500));
                match one {
                    Ok((f, n)) => {
                        fails.extend(f);
                        (0..6).for_each(|i| all[i] += n[i]);
                    }
                    Err(e) => {
                        let why = e.downcast_ref::<String>().cloned();
                        fails.push(format!("new ui seed {seed}: panicked {why:?}"));
                    }
                }
            }
            (fails, all)
        };
        let lanes: Vec<_> = (0..5).map(|n| s.spawn(move || lane(n))).collect();
        for l in lanes {
            let (f, n) = l.join().unwrap();
            fails.extend(f);
            (0..6).for_each(|i| all[i] += n[i]);
        }
    });
    eprintln!(
        "QCSTAT new ui: run keys, widget open, widget on a card, running, focus, videos {all:?}"
    );
    report("new ui", fails);
}

fn unescape(link: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut it = link.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let pair = [it.next()?, it.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&pair).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// `cents` as a person or a program writes it in a table.
fn amount(rng: &mut Rng, cents: i64) -> String {
    let v = cents.unsigned_abs();
    let grouped = |n: u64| {
        let s = n.to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out
    };
    let whole = if rng.coin() {
        grouped(v / 100)
    } else {
        (v / 100).to_string()
    };
    let body = if v % 100 == 0 {
        whole
    } else {
        format!("{whole}.{:02}", v % 100)
    };
    let body = match rng.below(5) {
        0 => format!("₩{body}"),
        1 => format!("{body}원"),
        2 => format!("${body}"),
        _ => body,
    };
    if cents >= 0 {
        return body;
    }
    match rng.below(4) {
        0 => format!("△{body}"),
        1 => format!("({body})"),
        2 => format!("\u{2212}{body}"),
        _ => format!("-{body}"),
    }
}

fn picture(rng: &mut Rng) -> image::RgbImage {
    let (w, h) = (1 + rng.below(40) as u32, 1 + rng.below(40) as u32);
    let k = rng.below(200) as u32;
    image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 5 + k) as u8, (y * 9) as u8, 90])
    })
}

fn one_case(seed: u64, ctx: &egui::Context) -> Vec<String> {
    let mut rng = Rng::new(seed ^ 0x009A_1227);
    let mut out = Vec::new();
    let tag = format!("qa seed {seed}");

    // A link leads where a person means it to.
    let (url, site, at) = video_link(&mut rng);
    let got = webvideo::link(&url);
    if got.as_ref().map(|l| &l.site) != site.as_ref() {
        out.push(format!(
            "{tag}: link {url} is {:?}, not {site:?}",
            got.as_ref().map(|l| &l.site)
        ));
    } else if got.as_ref().and_then(|l| l.at) != at {
        out.push(format!(
            "{tag}: start of {url} is {:?}, not {at:?}",
            got.and_then(|l| l.at)
        ));
    }
    let mut node = crate::node::PromptNode::new(1, "n".into(), String::new(), true, [0.0; 2]);
    node.mode = NodeMode::WebVideo;
    let ask = *rng.pick(&["무엇을 말하나요?", "", "첫 줄\n둘째 줄"]);
    node.prompt = match rng.below(3) {
        0 => format!("{url}\n{ask}"),
        1 => format!("{ask}\n{url}"),
        _ => format!("{ask} {url}"),
    };
    let named = webvideo::link_of(&node).is_some();
    webvideo::settle(&mut node);
    let kept = node.clone();
    webvideo::settle(&mut node);
    if node.prompt != kept.prompt || node.video != kept.video {
        out.push(format!("{tag}: settled twice {:?}", node.prompt));
    }
    if named && webvideo::link(&node.video.url).is_none() {
        out.push(format!("{tag}: the named link was lost: {:?}", node.prompt));
    }
    if site.is_some() && !named {
        out.push(format!("{tag}: the prompt's link {url} was not seen"));
    }
    if let Some(webvideo::Show::Page(html)) = webvideo::show(&node.video) {
        let src = html
            .split("src=\"")
            .nth(1)
            .and_then(|s| s.split('"').next());
        if src.is_none_or(|s| s.contains(['<', '>'])) || html.matches("src=").count() != 1 {
            out.push(format!("{tag}: player page {html}"));
        }
    }

    // A time is read as it is written.
    let secs = rng.below(400_000) as u32;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    for text in [
        webvideo::clock_text(secs),
        format!("{secs}"),
        format!("{h}시간 {m}분 {s}초"),
        format!("{h}h{m}m{s}s"),
        format!("{h}:{m}:{s}"),
    ] {
        if webvideo::clock(&text) != Some(secs) {
            out.push(format!(
                "{tag}: time {text:?} is {:?}, not {secs}",
                webvideo::clock(&text)
            ));
        }
    }

    // A column adds up to what it says, or has no sum.
    let rows = 1 + rng.below(7);
    let mut t = crate::node::NoteTable::new(1, rows + 1);
    t.rows[0][0] = "금액".into();
    let mut sum = 0i64;
    for row in t.rows.iter_mut().skip(1).take(rows) {
        let mut cents = rng.below(3_000_000) as i64 - 900_000;
        if rng.coin() {
            cents = cents / 100 * 100;
        }
        sum += cents;
        row[0] = amount(&mut rng, cents);
    }
    t.total = Some(crate::node::TableTotal::Sum);
    if let Some(Some(said)) = t.totals().map(|t| t[0].clone()) {
        let v = crate::dataprof::number(&said);
        if v.is_none_or(|v| (v * 100.0 - sum as f64).abs() > 0.5) {
            out.push(format!(
                "{tag}: sum of {:?} is {said:?}, not {}",
                t.rows,
                sum as f64 / 100.0
            ));
        }
    }

    // A shared text arrives as it is, or its start.
    let n = 1 + rng.below(60);
    let text: String = (0..n)
        .map(|_| *rng.pick(&WORDS))
        .collect::<Vec<_>>()
        .join(" ");
    for (link, head) in [
        (crate::share::whatsapp_url(&text), "https://wa.me/?text="),
        (
            crate::share::telegram_url(&text),
            "https://t.me/share/url?url=",
        ),
        (
            crate::share::x_url(&text),
            "https://x.com/intent/tweet?text=",
        ),
        (
            crate::share::threads_url(&text),
            "https://www.threads.com/intent/post?text=",
        ),
        (
            crate::share::linkedin_url(&text),
            "https://www.linkedin.com/feed/?shareActive=true&text=",
        ),
    ] {
        let told = link.strip_prefix(head).and_then(unescape);
        let start = told.as_deref().map(|t| t.trim_end_matches('…').trim());
        if link.len() > crate::share::MAX_LINK || !start.is_some_and(|s| text.trim().starts_with(s))
        {
            out.push(format!(
                "{tag}: {} bytes, {:?} of {text:?}",
                link.len(),
                start
            ));
        }
    }

    // How long a server asks to wait.
    let wait = 1 + rng.below(500) as u64;
    for body in [
        format!(r#"{{"error":{{"details":[{{"@type":"x"}},{{"retryDelay":"{wait}s"}}]}}}}"#),
        format!(r#"{{"error":{{"message":"Rate limit. Please try again in {wait}s. See"}}}}"#),
        format!(
            r#"[{{"error":{{"message":"Please try again in {}m{}s."}}}}]"#,
            wait / 60,
            wait % 60
        ),
        format!(
            r#"{{"error":{{"message":"try again in {}ms"}}}}"#,
            wait * 1000
        ),
    ] {
        if crate::retry::wait_in_body(&body) != Some(wait) {
            out.push(format!(
                "{tag}: {body} waits {:?}",
                crate::retry::wait_in_body(&body)
            ));
        }
    }

    // Lines sit on their side, inside the box.
    let words: String = (0..1 + rng.below(8))
        .map(|_| *rng.pick(&WORDS))
        .collect::<Vec<_>>()
        .join(" ");
    let wrap = rng.f(40.0, 400.0);
    let align = *rng.pick(&[TextAlign::Left, TextAlign::Center, TextAlign::Right]);
    let typing = rng.coin();
    let format = egui::TextFormat::simple(
        egui::FontId::proportional(rng.f(8.0, 40.0)),
        egui::Color32::BLACK,
    );
    // egui's own words may stick out by a letter; the side a text sits on adds nothing to that.
    let bare = crate::memofont::aligned_job(&words, format.clone(), wrap, TextAlign::Left, typing);
    let wide = ctx.fonts_mut(|f| f.layout_job(bare)).rect.width().max(wrap);
    let galley = ctx.fonts_mut(|f| {
        f.layout_job(crate::memofont::aligned_job(
            &words, format, wrap, align, typing,
        ))
    });
    let (left, right) = match align {
        TextAlign::Left => (0.0, wrap),
        TextAlign::Center => (-wrap / 2.0, wrap / 2.0),
        TextAlign::Right => (-wrap, 0.0),
    };
    for row in &galley.rows {
        // The spaces a line ends in may stick out, and one letter wider than the box.
        let ink: Vec<_> = row
            .glyphs
            .iter()
            .filter(|g| !g.chr.is_whitespace())
            .collect();
        let (Some(first), Some(last)) = (ink.first(), ink.last()) else {
            continue;
        };
        let (l, r) = (row.pos.x + first.pos.x, row.pos.x + last.max_x());
        if ink.len() > 1
            && !typing
            && (l < left - (wide - wrap) - 1.5 || r > right + (wide - wrap) + 1.5)
        {
            let text: String = row.glyphs.iter().map(|g| g.chr).collect();
            out.push(format!(
                "{tag}: {align:?} line {l}..{r} outside {left}..{right}: {text:?}"
            ));
        }
    }

    // A mark leaves a file what it was.
    let img = picture(&mut rng);
    for (ext, kind) in [
        ("png", image::ImageFormat::Png),
        ("jpg", image::ImageFormat::Jpeg),
    ] {
        let mut file = std::io::Cursor::new(Vec::new());
        img.write_to(&mut file, kind).unwrap();
        let file = file.into_inner();
        let made = crate::aimark::marked(ext, file.clone());
        let same = image::load_from_memory(&made).map(|m| m.to_rgb8()).ok()
            == image::load_from_memory(&file).map(|m| m.to_rgb8()).ok();
        if !same
            || !crate::aimark::tests::says(ext, &made)
            || crate::aimark::marked(ext, made.clone()) != made
        {
            out.push(format!("{tag}: {ext} {}x{}", img.width(), img.height()));
        }
    }
    let samples = rng.below(400);
    let mut wav =
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data"
            .to_vec();
    wav.extend((samples as u32).to_le_bytes());
    wav.extend((0..samples).map(|i| i as u8));
    let size = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&size.to_le_bytes());
    let made = crate::aimark::marked("wav", wav.clone());
    let told = u32::from_le_bytes(made[4..8].try_into().unwrap()) as usize;
    if told + 8 != made.len() || made.len() % 2 == 1 || made[8..wav.len()] != wav[8..] {
        out.push(format!("{tag}: wav of {samples}: {told} of {}", made.len()));
    }
    // The office formats, one of them for every eighth case.
    if seed % 8 == 0 {
        let ext = ["docx", "xlsx", "pptx", "hwpx"][(seed / 8 % 4) as usize];
        let mut text = String::from("# 제목\n\n");
        for _ in 0..1 + rng.below(6) {
            match rng.below(3) {
                0 => text += &format!("{}\n\n", rng.pick(&WORDS)),
                1 => {
                    text += &format!(
                        "| 품목 | 값 |\n|---|---|\n| {} | {} |\n\n",
                        rng.pick(&WORDS).replace('\n', " "),
                        rng.below(9999)
                    )
                }
                _ => text += &format!("- {}\n- 둘\n\n", rng.pick(&WORDS)),
            }
        }
        let design = crate::reportdesign::Design::plain();
        let name = format!("a.{ext}");
        match crate::filegen::render_as_text(
            crate::i18n::Lang::Ko,
            std::path::Path::new(&name),
            &text,
            "제목",
            &design,
        ) {
            Err(e) => out.push(format!("{tag}: {ext} not made: {e}")),
            Ok(plain) => {
                let made = crate::aimark::marked(ext, plain.clone());
                let whole = |file: &[u8]| -> Option<Vec<(String, usize)>> {
                    let mut z = zip::ZipArchive::new(std::io::Cursor::new(file)).ok()?;
                    (0..z.len())
                        .map(|i| {
                            use std::io::Read as _;
                            let mut p = z.by_index(i).ok()?;
                            let mut b = Vec::new();
                            p.read_to_end(&mut b).ok()?;
                            let name = p.name().ok()?.into_owned();
                            if name.ends_with(".xml")
                                || name.ends_with(".rels")
                                || name.ends_with(".hpf")
                            {
                                quick(&b)?;
                            }
                            Some((name, b.len()))
                        })
                        .collect()
                };
                if whole(&made).is_none() || !crate::aimark::tests::says(ext, &made) {
                    out.push(format!("{tag}: {ext} of {text:?} is broken"));
                }
            }
        }
    }
    out
}

/// Whether `xml` is well formed: its tags close in order, and no bare `&` or `<` is in it.
fn quick(xml: &[u8]) -> Option<()> {
    let text = std::str::from_utf8(xml).ok()?;
    let mut open: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        plain(&rest[..at])?;
        let end = at + rest[at..].find('>')?;
        let tag = &rest[at + 1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['?', '!']) {
            continue;
        }
        plain(tag)?;
        (tag.matches('"').count() % 2 == 0 && !tag.contains('<')).then_some(())?;
        if let Some(name) = tag.strip_prefix('/') {
            (open.pop()? == name.trim()).then_some(())?;
        } else if !tag.ends_with('/') {
            open.push(tag.split_whitespace().next()?);
        }
    }
    (open.is_empty() && rest.trim().is_empty()).then_some(())
}

fn plain(s: &str) -> Option<()> {
    let ok = |c: char| c >= ' ' || matches!(c, '\n' | '\r' | '\t');
    let ends = s
        .match_indices('&')
        .all(|(i, _)| s[i + 1..].find(';').is_some_and(|n| n < 9));
    (s.chars().all(ok) && ends).then_some(())
}

fn cases(from: u64) {
    let ctx = egui::Context::default();
    let _ = crate::theme::test_pass(&ctx, egui::RawInput::default(), |_| {});
    let mut fails = Vec::new();
    for seed in base() + from..base() + from + 2500 {
        fails.extend(one_case(seed, &ctx));
    }
    report("qa", fails);
}

#[test]
fn qa_new_ten_thousand_1() {
    cases(0);
}
#[test]
fn qa_new_ten_thousand_2() {
    cases(2500);
}
#[test]
fn qa_new_ten_thousand_3() {
    cases(5000);
}
#[test]
fn qa_new_ten_thousand_4() {
    cases(7500);
}
