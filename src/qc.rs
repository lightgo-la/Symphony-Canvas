//! QC: randomized checks over 10,000 cases each, for what the model-level usability suite
//! (`usability.rs`) does not reach.
//!
//! - Blueprint plans: random (often broken) planner answers through repair, checks, leaving
//!   nodes out, layout, plan JSON, and building in parts.
//! - Blueprint placement: random plans laid onto a live app, extending random canvases.
//! - UI: random input (clicks, right clicks, drags, keys, typing, wheel) and actions on a
//!   live headless app, frame by frame, checking the app state after every frame.
//!
//! Every case is generated from its seed by a deterministic PRNG, so a failure names a seed
//! that reproduces it.

use std::collections::HashSet;

use eframe::egui;

use crate::blueprint::{
    BATCH_NODES, BUILTIN, BlueprintPlan, COL_W, ExistingNode, PlanEnv, check_plan, flow_layout,
    keep_only, parse_batch, parse_plan, parse_plan_with, plan_to_json,
};
use crate::node::{NodeMode, PromptNode, creates_cycle, is_mutual_only};
use crate::state::App;

/// xorshift64.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(0xA5A5_1234)
            | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next() % 10_000) as f32 / 10_000.0 * (hi - lo)
    }
}

const TITLES: [&str; 7] = [
    "",
    "요약",
    "아주아주아주아주아주아주아주아주아주아주아주아주아주아주아주긴제목",
    "Draft \"A\"",
    "이모지 🎨🔥",
    "  공백  ",
    "\\ back\nslash",
];
const PROMPTS: [&str; 7] = [
    "",
    "   ",
    "핵심만 요약하세요",
    "각 {{item}}을 한 줄로",
    "긍정: 좋아\n부정: /싫|별로/\n기타: *",
    "{{1}}을 바탕으로 메일",
    "Write a haiku 🎋",
];
const BAD_MODES: [&str; 5] = ["teleport", "", "NORMAL", "translateen", " summarize "];

/// Modes a plan may name, by wire key.
fn mode_keys() -> Vec<&'static str> {
    NodeMode::ALL
        .iter()
        .map(|m| crate::blueprint::mode_name(*m))
        .collect()
}

/// A random environment: some modes off, some canvas nodes offered.
fn random_env(rng: &mut Rng) -> PlanEnv {
    let mut env = PlanEnv::default();
    for (mode, why) in [
        (NodeMode::Agent, "no MCP server"),
        (NodeMode::FileRead, "no folder"),
        (NodeMode::FileWrite, "no folder"),
        (NodeMode::Notify, "no alarm"),
    ] {
        if rng.coin() {
            env.unavailable.push((mode, why));
        }
    }
    for k in 0..rng.below(4) {
        env.existing.push(ExistingNode {
            id: 100 + k * 3,
            title: format!("기존 {k}"),
            mode: NodeMode::Normal,
            gist: "p".to_string(),
        });
    }
    env
}

/// A random planner answer of `n` nodes: valid and broken fields mixed, fields left out.
fn random_plan_json(rng: &mut Rng, n: usize, env: &PlanEnv) -> String {
    let keys = mode_keys();
    let existing: Vec<usize> = env.existing.iter().map(|e| e.id).collect();
    let mut nodes = Vec::with_capacity(n);
    for i in 0..n {
        let mut node = serde_json::Map::new();
        if rng.below(10) > 0 {
            node.insert("title".into(), (*rng.pick(&TITLES)).into());
        }
        if rng.below(10) > 0 {
            node.insert("prompt".into(), (*rng.pick(&PROMPTS)).into());
        }
        if rng.below(10) > 0 {
            let mode = if rng.below(8) == 0 {
                rng.pick(&BAD_MODES).to_string()
            } else {
                rng.pick(&keys).to_string()
            };
            node.insert("mode".into(), mode.into());
        }
        let ins: Vec<serde_json::Value> = (0..rng.below(4))
            .map(|_| match rng.below(9) {
                0 => serde_json::json!(i),                               // itself
                1 => serde_json::json!(n + rng.below(3)),                // past the end
                2 => serde_json::json!(rng.below(n.max(1))),             // anywhere (often forward)
                3 => serde_json::json!(-1),                              // negative
                4 => serde_json::json!(rng.below(n.max(1)).to_string()), // number as text
                5 => serde_json::Value::Null,
                _ => serde_json::json!(rng.below(i.max(1))), // earlier
            })
            .collect();
        if rng.below(12) == 0 {
            node.insert("inputs".into(), serde_json::Value::Null);
        } else {
            node.insert("inputs".into(), serde_json::json!(ins));
        }
        // Fields models without schema enforcement send as null.
        for field in ["title", "branch", "system", "mode"] {
            if rng.below(15) == 0 {
                node.insert(field.into(), serde_json::Value::Null);
            }
        }
        if rng.coin() {
            let t = *rng.pick(&[0.0_f32, 0.7, 2.0, -1.0, 7.5, 1e9]);
            node.insert("temperature".into(), serde_json::json!(t));
        }
        if rng.coin() {
            node.insert(
                "max_tokens".into(),
                serde_json::json!(*rng.pick(&[0_u32, 1, 500, 100_000])),
            );
        }
        if rng.coin() {
            node.insert(
                "branch".into(),
                (*rng.pick(&["", "긍정", "없는가지", "기타"])).into(),
            );
        }
        if rng.coin() {
            node.insert("memo".into(), (*rng.pick(&TITLES)).into());
        }
        for field in ["existing_inputs", "feeds"] {
            if rng.coin() {
                let ids: Vec<usize> = (0..rng.below(3))
                    .map(|_| {
                        if !existing.is_empty() && rng.below(3) > 0 {
                            *rng.pick(&existing)
                        } else {
                            999 + rng.below(3)
                        }
                    })
                    .collect();
                node.insert(field.into(), serde_json::json!(ids));
            }
        }
        nodes.push(serde_json::Value::Object(node));
    }
    let mut plan = serde_json::json!({ "nodes": nodes });
    if rng.coin() {
        plan["title"] = (*rng.pick(&TITLES)).into();
    }
    let text = plan.to_string();
    match rng.below(5) {
        0 => format!("물론이죠!\n```json\n{text}\n```\n끝."),
        _ => text,
    }
}

/// The structure every checked plan keeps: inputs only to earlier nodes, no self or
/// duplicate links, canvas ids only from the environment, prompts where a mode needs one,
/// settings in range.
fn plan_fails(seed: u64, plan: &BlueprintPlan, env: &PlanEnv, what: &str) -> Vec<String> {
    let mut out = Vec::new();
    let offered: HashSet<usize> = env.existing.iter().map(|e| e.id).collect();
    for (i, n) in plan.nodes.iter().enumerate() {
        let tag = format!("seed {seed} ({what}) node {i}");
        let uniq: HashSet<usize> = n.inputs.iter().copied().collect();
        if uniq.len() != n.inputs.len() {
            out.push(format!("{tag}: duplicate input"));
        }
        if n.inputs.iter().any(|s| *s >= i) {
            out.push(format!("{tag}: input not earlier {:?}", n.inputs));
        }
        for ids in [&n.existing_inputs, &n.feeds] {
            if ids.iter().any(|id| !offered.contains(id)) {
                out.push(format!("{tag}: canvas id not offered {ids:?}"));
            }
            let uniq: HashSet<usize> = ids.iter().copied().collect();
            if uniq.len() != ids.len() {
                out.push(format!("{tag}: duplicate canvas id"));
            }
        }
        if n.feeds.iter().any(|f| n.existing_inputs.contains(f)) {
            out.push(format!("{tag}: reads and feeds the same canvas node"));
        }
        if n.title.trim().is_empty() {
            out.push(format!("{tag}: empty title"));
        }
        if n.mode.needs_prompt() && n.prompt.trim().is_empty() {
            out.push(format!("{tag}: empty prompt for {:?}", n.mode));
        }
        if n.temperature.is_some_and(|t| !(0.0..=2.0).contains(&t)) {
            out.push(format!("{tag}: temperature {:?}", n.temperature));
        }
        if n.max_tokens == Some(0) {
            out.push(format!("{tag}: max_tokens 0"));
        }
        if n.mode == NodeMode::Unknown {
            out.push(format!("{tag}: unknown mode kept"));
        }
    }
    out
}

/// One blueprint plan case: parse, structure, leaving nodes out, layout, plan JSON round
/// trip, and building the same plan in parts.
fn eval_plan(seed: u64) -> Vec<String> {
    let mut rng = Rng::new(seed);
    let env = random_env(&mut rng);
    let n = if rng.below(20) == 0 {
        30 + rng.below(40)
    } else {
        rng.below(16)
    };
    let text = random_plan_json(&mut rng, n, &env);
    let plan = match parse_plan_with(&text, &env) {
        Ok(plan) => plan,
        Err(e) if n == 0 => {
            let _ = e;
            return Vec::new();
        }
        Err(e) => return vec![format!("seed {seed}: {n}-node answer refused: {e}")],
    };
    let mut out = plan_fails(seed, &plan, &env, "parse");
    if plan.nodes.len() != n {
        out.push(format!(
            "seed {seed}: {n} nodes became {}",
            plan.nodes.len()
        ));
    }
    // Leaving nodes out keeps the structure.
    let keep: Vec<bool> = (0..n).map(|_| rng.below(4) > 0).collect();
    let kept = keep_only(&plan, &keep);
    if kept.nodes.len() != keep.iter().filter(|k| **k).count() {
        out.push(format!("seed {seed}: keep_only count"));
    }
    out.extend(plan_fails(seed, &kept, &env, "keep_only"));
    // Layout: one spot per node, readers right of what they read.
    let pos = flow_layout(&plan);
    let spots: HashSet<(i64, i64)> = pos.iter().map(|p| (p[0] as i64, p[1] as i64)).collect();
    if spots.len() != pos.len() {
        out.push(format!("seed {seed}: two nodes on one spot"));
    }
    for (i, node) in plan.nodes.iter().enumerate() {
        for &s in &node.inputs {
            if pos[i][0] < pos[s][0] + COL_W - 0.5 {
                out.push(format!("seed {seed}: node {i} not right of input {s}"));
            }
        }
    }
    // Plan JSON round trip (revise, save, export).
    match parse_plan(&plan_to_json(&plan)) {
        Ok(back) => {
            let shape = |p: &BlueprintPlan| -> Vec<(String, NodeMode, Vec<usize>)> {
                p.nodes
                    .iter()
                    .map(|n| (n.title.clone(), n.mode, n.inputs.clone()))
                    .collect()
            };
            if shape(&back) != shape(&plan) {
                out.push(format!(
                    "seed {seed}: plan JSON round trip changed the plan"
                ));
            }
        }
        Err(e) => out.push(format!("seed {seed}: plan JSON unreadable: {e}")),
    }
    // Built in parts: the same plan, part by part.
    if n > 0 {
        let full: serde_json::Value = serde_json::from_str(&plan_to_json(&plan)).unwrap();
        let all = full["nodes"].as_array().cloned().unwrap_or_default();
        let mut done = Vec::new();
        let mut warnings = Vec::new();
        for chunk in all.chunks(BATCH_NODES) {
            let part = serde_json::json!({ "nodes": chunk }).to_string();
            match parse_batch(&part, done.len(), BATCH_NODES, &env, &mut warnings) {
                Ok((_, nodes)) => done.extend(nodes),
                Err(e) => {
                    out.push(format!("seed {seed}: part refused: {e}"));
                    break;
                }
            }
        }
        let parts = BlueprintPlan {
            title: String::new(),
            nodes: done,
            warnings: Vec::new(),
        };
        if parts.nodes.len() != plan.nodes.len()
            || parts
                .nodes
                .iter()
                .zip(&plan.nodes)
                .any(|(a, b)| a.inputs != b.inputs || a.mode != b.mode)
        {
            out.push(format!("seed {seed}: building in parts gave another plan"));
        }
        out.extend(plan_fails(seed, &parts, &env, "parts"));
        let _ = check_plan(&parts, &env);
    }
    out
}

/// A headless app with a deterministic start state and the offline Mock provider.
fn test_app(ctx: &egui::Context) -> (App, eframe::Frame) {
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc);
    app.nodes.clear();
    app.next_id = 1;
    app.selected.clear();
    app.scroll_zones.clear();
    app.zoom = 1.0;
    app.canvas = [0.0, 0.0];
    app.frame_view_pending = false;
    app.show_minimap = false;
    app.results_open = false;
    app.config = crate::store::AppConfig {
        provider: crate::store::Provider::Mock,
        ..crate::store::AppConfig::default()
    };
    (app, eframe::Frame::_new_kittest())
}

/// What must hold on the canvas at all times.
fn app_fails(tag: &str, app: &App) -> Vec<String> {
    let mut out = Vec::new();
    let ids: HashSet<usize> = app.nodes.iter().map(|n| n.id).collect();
    if ids.len() != app.nodes.len() {
        out.push(format!("{tag}: duplicate node id"));
    }
    if app.nodes.iter().any(|n| n.id >= app.next_id) {
        out.push(format!("{tag}: next_id {} not past every id", app.next_id));
    }
    for n in &app.nodes {
        let uniq: HashSet<usize> = n.inputs.iter().copied().collect();
        if uniq.len() != n.inputs.len() {
            out.push(format!("{tag}: node {} duplicate input", n.id));
        }
        for src in &n.inputs {
            if *src == n.id {
                out.push(format!("{tag}: node {} reads itself", n.id));
            }
            if !ids.contains(src) {
                out.push(format!("{tag}: node {} reads missing {src}", n.id));
            }
            if creates_cycle(&app.nodes, n.id, *src) && !is_mutual_only(&app.nodes, n.id, *src) {
                out.push(format!("{tag}: node {} in a long loop", n.id));
            }
        }
        if !(n.pos[0].is_finite() && n.pos[1].is_finite()) {
            out.push(format!("{tag}: node {} position {:?}", n.id, n.pos));
        }
        if !(n.width_scale >= crate::node::MIN_SCALE && n.height_scale >= crate::node::MIN_SCALE) {
            out.push(format!(
                "{tag}: node {} scale {} x {}",
                n.id, n.width_scale, n.height_scale
            ));
        }
    }
    let notes: HashSet<usize> = app.notes.iter().map(|n| n.id).collect();
    if notes.len() != app.notes.len() {
        out.push(format!("{tag}: duplicate note id"));
    }
    for note in &app.notes {
        if note.size[0] < crate::node::NOTE_MIN[0] - 0.01
            || note.size[1] < crate::node::NOTE_MIN[1] - 0.01
            || !note.pos.iter().chain(&note.size).all(|v| v.is_finite())
        {
            out.push(format!(
                "{tag}: note {} rect {:?} {:?}",
                note.id, note.pos, note.size
            ));
        }
    }
    let groups: HashSet<usize> = app.groups.iter().map(|g| g.id).collect();
    if groups.len() != app.groups.len() {
        out.push(format!("{tag}: duplicate group id"));
    }
    if !(app.zoom.is_finite() && app.zoom > 0.0) || !app.canvas.iter().all(|v| v.is_finite()) {
        out.push(format!("{tag}: view {} {:?}", app.zoom, app.canvas));
    }
    out
}

/// One placement case on `app`: a random canvas, a random plan extending some of it.
fn eval_apply(seed: u64, app: &mut App) -> Vec<String> {
    let mut rng = Rng::new(seed ^ 0x5151);
    app.nodes.clear();
    app.groups.clear();
    app.undo.clear();
    app.redo.clear();
    app.next_id = 1;
    app.selected.clear();
    app.blueprint_group = rng.coin();
    for _ in 0..rng.below(5) {
        let id = app.next_id;
        app.add_node(format!("기존 {id}"), "p".to_string(), true);
    }
    // Random existing links (cycle rule as the app).
    for _ in 0..rng.below(5) {
        if app.nodes.len() < 2 {
            break;
        }
        let a = app.nodes[rng.below(app.nodes.len())].id;
        let b = app.nodes[rng.below(app.nodes.len())].id;
        if a != b
            && !crate::node::blocked_cycle(&app.nodes, b, a)
            && let Some(n) = app.nodes.iter_mut().find(|n| n.id == b)
        {
            n.add_input(a);
        }
    }
    let mut env = random_env(&mut rng);
    env.existing = app
        .nodes
        .iter()
        .filter(|_| rng.coin())
        .map(|n| ExistingNode {
            id: n.id,
            title: n.title.clone(),
            mode: n.mode,
            gist: String::new(),
        })
        .collect();
    let n = 1 + rng.below(14);
    let text = random_plan_json(&mut rng, n, &env);
    let Ok(plan) = parse_plan_with(&text, &env) else {
        return vec![format!("seed {seed}: apply case refused")];
    };
    let keep: Vec<bool> = (0..n).map(|_| rng.below(5) > 0).collect();
    let plan = keep_only(&plan, &keep);
    let before = app.nodes.len();
    let groups_before = app.groups.len();
    let made = app.apply_blueprint(plan.clone());
    let tag = format!("seed {seed} (apply)");
    let mut out = app_fails(&tag, app);
    if made != plan.nodes.len() || app.nodes.len() != before + made {
        out.push(format!("{tag}: made {made} of {}", plan.nodes.len()));
    }
    if app.blueprint_group && made > 1 && app.groups.len() != groups_before + 1 {
        out.push(format!("{tag}: no group around the plan"));
    }
    if made > 0 && app.selected.len() != made {
        out.push(format!("{tag}: selection is not the new nodes"));
    }
    // Every link a node was planned to read from the canvas is there.
    for (k, spec) in plan.nodes.iter().enumerate() {
        let node = &app.nodes[before + k];
        for e in &spec.existing_inputs {
            if !node.inputs.contains(e) {
                out.push(format!("{tag}: planned canvas input {e} missing"));
            }
        }
    }
    if made > 0 {
        app.undo();
        if app.nodes.len() != before || app.groups.len() != groups_before {
            out.push(format!("{tag}: one undo did not take the plan away"));
        }
    }
    out
}

/// A point to aim at: often on a card, a note, or a panel edge; else anywhere.
fn aim(rng: &mut Rng, app: &App) -> egui::Pos2 {
    let any = || egui::pos2(0.0, 0.0);
    let _ = any;
    match rng.below(10) {
        0..=3 if !app.nodes.is_empty() => {
            let n = &app.nodes[rng.below(app.nodes.len())];
            match n.last_rect {
                Some(r) => egui::pos2(rng.f(r[0] - 6.0, r[2] + 6.0), rng.f(r[1] - 6.0, r[3] + 6.0)),
                None => egui::pos2(rng.f(0.0, 1100.0), rng.f(0.0, 700.0)),
            }
        }
        4 if !app.notes.is_empty() => {
            let note = &app.notes[rng.below(app.notes.len())];
            let z = app.zoom;
            egui::pos2(
                app.canvas[0] + (note.pos[0] + rng.f(0.0, note.size[0])) * z,
                app.canvas[1] + (note.pos[1] + rng.f(0.0, note.size[1])) * z,
            )
        }
        5 => {
            let c = app.central_rect.unwrap_or([224.0, 0.0, 1100.0, 678.0]);
            let x = if rng.coin() { c[0] } else { c[2] };
            egui::pos2(x + rng.f(-6.0, 6.0), rng.f(20.0, 650.0))
        }
        _ => egui::pos2(rng.f(0.0, 1100.0), rng.f(0.0, 700.0)),
    }
}

fn button(
    at: egui::Pos2,
    button: egui::PointerButton,
    pressed: bool,
    mods: egui::Modifiers,
) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: mods,
    }
}

/// Points at the seam between each side panel and the canvas: something opaque must be
/// drawn there (an unpainted strip shows the window's near-black clear color).
fn seam_holes(out: egui::FullOutput, ctx: &egui::Context, app: &App) -> Vec<egui::Pos2> {
    let Some(c) = app.central_rect else {
        return Vec::new();
    };
    let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
    let edge = |p1: egui::Pos2, p2: egui::Pos2, p3: egui::Pos2| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let covered = |p: egui::Pos2| {
        prims.iter().any(|cp| {
            let egui::epaint::Primitive::Mesh(m) = &cp.primitive else {
                return false;
            };
            cp.clip_rect.contains(p)
                && m.indices.chunks(3).any(|tri| {
                    let [a, b, cc] = [tri[0], tri[1], tri[2]].map(|i| &m.vertices[i as usize]);
                    if a.color.a() < 250 {
                        return false;
                    }
                    let d = [
                        edge(p, a.pos, b.pos),
                        edge(p, b.pos, cc.pos),
                        edge(p, cc.pos, a.pos),
                    ];
                    !(d.iter().any(|v| *v < 0.0) && d.iter().any(|v| *v > 0.0))
                })
        })
    };
    let mut holes = Vec::new();
    let mut xs = vec![c[0] - 2.5, c[0] + 2.5];
    if app.results_open {
        xs.extend([c[2] - 2.5, c[2] + 2.5]);
    }
    let mut y = c[1] + 20.5;
    while y < c[3] - 20.0 {
        for &x in &xs {
            let p = egui::pos2(x, y);
            if !covered(p) {
                holes.push(p);
            }
        }
        y += 37.0;
    }
    holes
}

/// One UI session of `frames` frames from `seed`; returns broken checks.
fn ui_session(seed: u64, frames: usize) -> Vec<String> {
    let mut rng = Rng::new(seed ^ 0xC0FFEE);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = test_app(&ctx);
    // From the 800x500 minimum window up to a large one.
    let size = *rng.pick(&[
        [1100.0_f32, 700.0],
        [800.0, 500.0],
        [1600.0, 1000.0],
        [960.0, 540.0],
    ]);
    let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(size[0], size[1]));
    let run = |app: &mut App, frame: &mut eframe::Frame, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        crate::theme::test_pass(&ctx, input, |ctx| App::update(app, ctx, frame))
    };
    let _ = run(&mut app, &mut frame, vec![]);
    for i in 0..4 {
        app.add_node(format!("카드 {i}"), "프롬프트".to_string(), true);
    }
    if app.nodes.len() >= 2 {
        let (a, b) = (app.nodes[0].id, app.nodes[1].id);
        app.nodes[1].add_input(a);
        let _ = b;
    }
    app.add_note(None);
    let mut fails = Vec::new();
    let mut held: Option<(egui::PointerButton, usize)> = None;
    let mut at = egui::pos2(500.0, 300.0);
    for f in 0..frames {
        let mut events = Vec::new();
        if let Some((b, left)) = held {
            // Keep dragging, then let go.
            at += egui::vec2(rng.f(-40.0, 40.0), rng.f(-30.0, 30.0));
            events.push(egui::Event::PointerMoved(at));
            if left == 0 {
                events.push(button(at, b, false, egui::Modifiers::NONE));
                held = None;
            } else {
                held = Some((b, left - 1));
            }
        } else {
            let mods = match rng.below(8) {
                0 => egui::Modifiers::CTRL,
                1 => egui::Modifiers::SHIFT,
                _ => egui::Modifiers::NONE,
            };
            match rng.below(100) {
                0..=24 => {
                    at = aim(&mut rng, &app);
                    events.push(egui::Event::PointerMoved(at));
                }
                25..=39 => {
                    at = aim(&mut rng, &app);
                    events.push(egui::Event::PointerMoved(at));
                    events.push(button(at, egui::PointerButton::Primary, true, mods));
                    events.push(button(at, egui::PointerButton::Primary, false, mods));
                }
                40..=49 => {
                    at = aim(&mut rng, &app);
                    events.push(egui::Event::PointerMoved(at));
                    events.push(button(at, egui::PointerButton::Secondary, true, mods));
                    events.push(button(at, egui::PointerButton::Secondary, false, mods));
                }
                50..=59 => {
                    at = aim(&mut rng, &app);
                    events.push(egui::Event::PointerMoved(at));
                    events.push(button(at, egui::PointerButton::Primary, true, mods));
                    held = Some((egui::PointerButton::Primary, 1 + rng.below(6)));
                }
                60..=67 => {
                    let key = *rng.pick(&[
                        egui::Key::Escape,
                        egui::Key::Delete,
                        egui::Key::L,
                        egui::Key::F,
                        egui::Key::Enter,
                        egui::Key::A,
                        egui::Key::Z,
                        egui::Key::Y,
                        egui::Key::D,
                        egui::Key::G,
                        egui::Key::Num0,
                        egui::Key::Tab,
                        egui::Key::Space,
                        egui::Key::S,
                        egui::Key::E,
                        egui::Key::K,
                        egui::Key::P,
                        egui::Key::W,
                        egui::Key::V,
                        egui::Key::N,
                        egui::Key::M,
                        egui::Key::F1,
                        egui::Key::F2,
                        egui::Key::F8,
                        egui::Key::Num1,
                        egui::Key::Num3,
                        egui::Key::OpenBracket,
                        egui::Key::CloseBracket,
                        egui::Key::Backspace,
                        egui::Key::ArrowRight,
                        egui::Key::ArrowUp,
                    ]);
                    events.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    });
                }
                68..=73 => {
                    events.push(egui::Event::Text(
                        (*rng.pick(&["가", "a", "1", " ", "\n"])).to_string(),
                    ));
                }
                74..=79 => {
                    at = aim(&mut rng, &app);
                    events.push(egui::Event::PointerMoved(at));
                    events.push(egui::Event::MouseWheel {
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, rng.f(-120.0, 120.0)),
                        modifiers: mods,
                    });
                }
                _ => match rng.below(14) {
                    0 => {
                        let id = app.next_id;
                        app.add_node(format!("추가 {id}"), "p".to_string(), rng.coin());
                    }
                    1 => {
                        let p = [rng.f(-400.0, 1400.0), rng.f(-300.0, 900.0)];
                        app.add_note(Some(p));
                    }
                    2 => {
                        let (name, json) = *rng.pick(BUILTIN);
                        app.blueprint_extend = rng.coin();
                        app.load_blueprint_json(name, json);
                        if rng.coin() {
                            app.add_blueprint_preview();
                        }
                    }
                    3 => app.results_open = !app.results_open,
                    4 => {
                        app.config.lang = if rng.coin() {
                            crate::i18n::Lang::En
                        } else {
                            crate::i18n::Lang::Ko
                        }
                    }
                    5 => app.zoom = *rng.pick(&[0.15_f32, 0.3, 0.5, 1.0, 1.7, 3.0]),
                    6 if !app.nodes.is_empty() => {
                        let i = rng.below(app.nodes.len());
                        app.nodes[i].title_only = !app.nodes[i].title_only;
                    }
                    7 => app.undo(),
                    8 => app.redo(),
                    9 if !app.nodes.is_empty() => {
                        let i = rng.below(app.nodes.len());
                        app.nodes[i].card_bg = rng.coin().then_some([40, 44, 52]);
                        app.nodes[i].memo = if rng.coin() {
                            "메모 🎨\n둘째 줄\n셋째\n넷째".to_string()
                        } else {
                            String::new()
                        };
                    }
                    10 => app.blueprint_open = !app.blueprint_open,
                    11 => app.select_all(),
                    12 if rng.below(20) == 0 => app.reset_workspace(),
                    _ => app.canvas = [rng.f(-800.0, 800.0), rng.f(-600.0, 600.0)],
                },
            }
        }
        let out = run(&mut app, &mut frame, events);
        if std::env::var("QC_STATS").is_ok() {
            let popup = egui::Popup::is_any_open(&ctx);
            STATS.with(|s| {
                let mut s = s.borrow_mut();
                s[0] += popup as usize;
                s[1] += app.text_menu.is_some() as usize;
                s[2] = s[2].max(app.nodes.len());
                s[3] = s[3].max(app.notes.len());
                s[4] += (!app.selected.is_empty()) as usize;
                s[5] += app.blueprint_preview.is_some() as usize;
                s[6] += app.linking.is_some() as usize;
                s[7] += app.editing_title.is_some() as usize;
                s[8] += app.groups.len().min(1);
                s[9] += ctx.memory(|m| m.focused()).is_some() as usize;
            });
        }
        let tag = format!("ui seed {seed} frame {f}");
        fails.extend(app_fails(&tag, &app));
        if f % 250 == 249 {
            for p in seam_holes(out, &ctx, &app) {
                fails.push(format!("{tag}: unpainted panel seam at {p:?}"));
            }
        }
        if fails.len() > 20 {
            break;
        }
    }
    fails
}

fn report(name: &str, fails: Vec<String>) {
    assert!(
        fails.is_empty(),
        "{name}: {} failures\n{}",
        fails.len(),
        fails
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// 10,000 random planner answers.
#[test]
fn qc_blueprint_ten_thousand_plans() {
    let mut fails = Vec::new();
    for seed in 0..10_000_u64 {
        fails.extend(eval_plan(seed));
        if fails.len() > 50 {
            break;
        }
    }
    report("blueprint plans", fails);
}

/// 10,000 random plans laid onto live canvases.
#[test]
fn qc_blueprint_ten_thousand_placements() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = test_app(&ctx);
    let mut fails = Vec::new();
    for seed in 0..10_000_u64 {
        fails.extend(eval_apply(seed, &mut app));
        if fails.len() > 50 {
            break;
        }
    }
    report("blueprint placement", fails);
}

thread_local! {
    static STATS: std::cell::RefCell<[usize; 10]> = const { std::cell::RefCell::new([0; 10]) };
}

/// 10,000 frames of random input over 20 live sessions.
#[test]
fn qc_ui_ten_thousand_frames() {
    let mut fails = Vec::new();
    for seed in 0..20_u64 {
        fails.extend(ui_session(seed, 500));
        if fails.len() > 50 {
            break;
        }
    }
    if std::env::var("QC_STATS").is_ok() {
        STATS.with(|s| {
            eprintln!(
                "QC frames with: popup {} · text menu {} · max nodes {} · max notes {} · selection {} · preview {} · linking {} · title edit {} · groups {} · focus {}",
                s.borrow()[0], s.borrow()[1], s.borrow()[2], s.borrow()[3], s.borrow()[4],
                s.borrow()[5], s.borrow()[6], s.borrow()[7], s.borrow()[8], s.borrow()[9]
            )
        });
    }
    report("ui", fails);
}

#[test]
fn qc_layout_keeps_columns() {
    // Sanity for the layout constant the plan checks lean on.
    let plan = parse_plan(
        r#"{"nodes":[{"title":"a","prompt":"p"},{"title":"b","prompt":"q","inputs":[0]}]}"#,
    )
    .unwrap();
    assert_eq!(flow_layout(&plan)[1][0], COL_W);
    let _: Option<&PromptNode> = None;
}
