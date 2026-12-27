//! QC: randomized checks over 10,000 cases each, for what the model-level usability suite
//! (`usability.rs`) does not reach.
//!
//! - Blueprint plans: random (often broken) planner answers through repair, checks, leaving
//!   nodes out, layout, plan JSON, and building in parts.
//! - Blueprint placement: random plans laid onto a live app, extending random canvases.
//! - UI: random input (clicks, right clicks, drags, keys, typing, wheel) and actions on a
//!   live headless app, frame by frame, checking the app state after every frame.
//! - Canvas items (12-20): text boxes, tables, picture notes and the canvas picture, through
//!   the app's own operations, undo and redo, saving and opening.
//!
//! Every case is generated from its seed by a deterministic PRNG, so a failure names a seed
//! that reproduces it.

use std::collections::HashSet;

use eframe::egui;

use crate::blueprint::{
    BATCH_NODES, BlueprintPlan, COL_W, ExistingNode, PlanEnv, check_plan, flow_layout, keep_only,
    parse_batch, parse_plan, parse_plan_with, plan_to_json,
};
use crate::node::{NodeMode, PromptNode, creates_cycle, is_mutual_only};
use crate::state::App;

/// Another ten thousand: `QC_SEED` is where the seeds start.
pub(crate) fn base() -> u64 {
    std::env::var("QC_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// xorshift64.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(0xA5A5_1234)
            | 1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    pub(crate) fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub(crate) fn f(&mut self, lo: f32, hi: f32) -> f32 {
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
    for k in 0..rng.below(3) {
        env.bases.push(format!("묶음 {k}"));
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
        if rng.coin() {
            let base = *rng.pick(&["", "묶음 0", "묶음 1", "없는 묶음"]);
            node.insert("knowledge".into(), base.into());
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
        if n.needs_prompt() && n.prompt.trim().is_empty() {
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
        let searches = matches!(n.mode, NodeMode::Knowledge | NodeMode::KnowledgeAnswer);
        if !n.knowledge.is_empty() && !(searches && env.bases.contains(&n.knowledge)) {
            out.push(format!("{tag}: {:?} searches {:?}", n.mode, n.knowledge));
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
pub(crate) fn test_app(ctx: &egui::Context) -> (App, eframe::Frame) {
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
pub(crate) fn app_fails(tag: &str, app: &App) -> Vec<String> {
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
        if !(n.width_scale >= crate::node::MIN_SCALE
            && n.height_scale >= crate::node::MIN_HEIGHT_SCALE
            && n.fold_scale >= crate::node::MIN_SCALE)
        {
            out.push(format!(
                "{tag}: node {} scale {} x {} (folded {})",
                n.id, n.width_scale, n.height_scale, n.fold_scale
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
pub(crate) fn ui_session(seed: u64, frames: usize) -> Vec<String> {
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
    // Every second session in a gradient design: nothing but the pictures drawn on demand
    // went through its rails, title bars, buttons and canvas (12-24, D9).
    if seed % 2 == 1 {
        let design = crate::gradient::themes().nth(seed as usize % 20);
        app.config.theme = design.unwrap();
        crate::theme::dress(&ctx, app.config.theme);
    }
    for i in 0..4 {
        app.add_node(format!("카드 {i}"), "프롬프트".to_string(), true);
    }
    if app.nodes.len() >= 2 {
        let (a, b) = (app.nodes[0].id, app.nodes[1].id);
        app.nodes[1].add_input(a);
        let _ = b;
    }
    app.add_note(None);
    app.add_text_box(Some([60.0, 420.0]));
    app.add_table_note(Some([420.0, 380.0]), 3, 3);
    let shots = crate::store::TestDir::new(&format!("qc-shots-{seed}"));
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
                _ => match rng.below(20) {
                    0 => {
                        let id = app.next_id;
                        app.add_node(format!("추가 {id}"), "p".to_string(), rng.coin());
                    }
                    1 => {
                        let p = [rng.f(-400.0, 1400.0), rng.f(-300.0, 900.0)];
                        app.add_note(Some(p));
                    }
                    2 => {
                        let sample = rng.below(crate::samples::BUILTIN.len());
                        app.blueprint_extend = rng.coin();
                        app.load_sample(sample);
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
                    13 => {
                        app.add_text_box(Some([rng.f(-200.0, 1000.0), rng.f(-100.0, 700.0)]));
                    }
                    14 => {
                        let p = [rng.f(-200.0, 1000.0), rng.f(-100.0, 700.0)];
                        app.add_table_note(Some(p), 1 + rng.below(8), 1 + rng.below(8));
                    }
                    15..=17 => {
                        let tables: Vec<usize> = app
                            .notes
                            .iter()
                            .filter(|n| n.is_table())
                            .map(|n| n.id)
                            .collect();
                        if !tables.is_empty() {
                            let id = tables[rng.below(tables.len())];
                            let (rows, cols) = table_dims(&app, id);
                            let (r, c) = (rng.below(rows + 1), rng.below(cols + 1));
                            match rng.below(3) {
                                0 => app.table_op(id, [r, c], random_table_op(&mut rng)),
                                1 => {
                                    let text = random_range(&mut rng);
                                    app.paste_into_table(id, r, c, &text);
                                }
                                _ => {
                                    // A click on a cell, as the table's own click does.
                                    app.note_cell = Some((id, r, c));
                                    app.note_cell_focus = true;
                                }
                            }
                        }
                    }
                    18 => {
                        let path = shots.path().join(format!("shot-{f}.png"));
                        app.shoot_canvas(&path, rng.coin());
                    }
                    _ => app.canvas = [rng.f(-800.0, 800.0), rng.f(-600.0, 600.0)],
                },
            }
        }
        let out = run(&mut app, &mut frame, events);
        // The window's picture: most come back, some never do (a window not drawn).
        let asked: Vec<egui::ScreenshotCallback> = out
            .viewport_output
            .values()
            .flat_map(|v| v.commands.iter())
            .filter_map(|c| match c {
                egui::ViewportCommand::Screenshot(cb) => Some(cb.clone()),
                _ => None,
            })
            .collect();
        for cb in asked {
            if rng.below(8) != 0 {
                let ppp = out.pixels_per_point;
                let px = [(size[0] * ppp) as usize, (size[1] * ppp) as usize];
                cb.complete(std::sync::Arc::new(egui::ColorImage::filled(
                    px,
                    egui::Color32::from_rgb(20, 120, 220),
                )));
            }
            STATS.with(|s| s.borrow_mut()[12] += 1);
        }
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
                s[10] += app.note_cell.is_some() as usize;
                s[11] = s[11].max(app.notes.iter().filter(|n| n.is_table()).count());
            });
        }
        let tag = format!("ui seed {seed} frame {f}");
        fails.extend(app_fails(&tag, &app));
        fails.extend(item_fails(&tag, &app));
        if f % 250 == 249 {
            for p in seam_holes(out, &ctx, &app) {
                fails.push(format!("{tag}: unpainted panel seam at {p:?}"));
            }
        }
        if fails.len() > 20 {
            break;
        }
    }
    // Every canvas picture written is a whole picture of no more than the window.
    let start = std::time::Instant::now();
    while app.canvas_save.is_some() && start.elapsed().as_secs() < 30 {
        let _ = run(&mut app, &mut frame, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for entry in std::fs::read_dir(shots.path())
        .into_iter()
        .flatten()
        .flatten()
    {
        match image::open(entry.path()) {
            Ok(img) if img.width() > 0 && img.height() > 0 => {
                if img.width() as f32 > size[0] + 1.0 || img.height() as f32 > size[1] + 1.0 {
                    fails.push(format!(
                        "ui seed {seed}: picture {}x{}",
                        img.width(),
                        img.height()
                    ));
                }
                STATS.with(|s| s.borrow_mut()[13] += 1);
            }
            other => fails.push(format!(
                "ui seed {seed}: canvas picture {:?} unreadable: {:?}",
                entry.file_name(),
                other.err()
            )),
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
    for seed in base()..base() + 10_000 {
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
    for seed in base()..base() + 10_000 {
        fails.extend(eval_apply(seed, &mut app));
        if fails.len() > 50 {
            break;
        }
    }
    report("blueprint placement", fails);
}

thread_local! {
    static STATS: std::cell::RefCell<[usize; 14]> = const { std::cell::RefCell::new([0; 14]) };
}

/// 10,000 frames of random input over 20 live sessions.
#[test]
fn qc_ui_ten_thousand_frames() {
    const LANES: u64 = 5;
    // Several at a time: one after another they took three minutes, longer than all the
    // other tests of a shard. Each session has a context, an app and a seed of its own.
    let lane = |lane: u64| {
        let mut fails = Vec::new();
        for seed in (base() + lane..base() + 20).step_by(LANES as usize) {
            fails.extend(ui_session(seed, 500));
            if fails.len() > 20 {
                break;
            }
        }
        (fails, STATS.with(|s| *s.borrow()))
    };
    let mut fails = Vec::new();
    let mut s = [0usize; 14];
    std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..LANES).map(|n| scope.spawn(move || lane(n))).collect();
        for done in lanes {
            let (broken, seen) = done.join().expect("a session panicked");
            fails.extend(broken);
            for (i, n) in seen.into_iter().enumerate() {
                // The most cards, notes and tables at once; the rest are counts.
                s[i] = if matches!(i, 2 | 3 | 11) {
                    s[i].max(n)
                } else {
                    s[i] + n
                };
            }
        }
    });
    if std::env::var("QC_STATS").is_ok() {
        eprintln!(
            "QC frames with: popup {} · text menu {} · max nodes {} · max notes {} · selection {} · preview {} · linking {} · title edit {} · groups {} · focus {} · cell typed in {} · max tables {} · pictures asked {} · pictures saved {}",
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9], s[10], s[11], s[12], s[13]
        );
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

// ---- Canvas items (12-20): text boxes, tables, picture notes and the canvas picture ----

/// What must hold for every table on the canvas, and for a picture of the canvas.
pub(crate) fn item_fails(tag: &str, app: &App) -> Vec<String> {
    use crate::node::{
        NOTE_HEAD, TABLE_CELL_MAX, TABLE_COL_MIN, TABLE_MAX_COLS, TABLE_MAX_ROWS, TABLE_PAD,
        TABLE_ROW_H,
    };
    let mut out = Vec::new();
    for n in &app.notes {
        if n.table.is_some() && (n.text_box || n.image.is_some()) {
            out.push(format!(
                "{tag}: note {} is a table and something else",
                n.id
            ));
        }
        let Some(t) = &n.table else {
            continue;
        };
        let (rows, cols) = (t.rows.len(), t.cols());
        if rows == 0 || rows > TABLE_MAX_ROWS || cols == 0 || cols > TABLE_MAX_COLS {
            out.push(format!("{tag}: table {} is {rows}x{cols}", n.id));
            continue;
        }
        if t.rows.iter().any(|r| r.len() != cols) {
            out.push(format!("{tag}: table {} has ragged rows", n.id));
        }
        for cell in t.rows.iter().flatten() {
            // A cell may hold lines (12-20), never tabs or CRs. Spaces at its end are words
            // still being typed.
            if cell.chars().count() > TABLE_CELL_MAX || cell.contains(['\r', '\t']) {
                out.push(format!(
                    "{tag}: table {} cell {:?}",
                    n.id,
                    cell.chars().take(30).collect::<String>()
                ));
                break;
            }
        }
        if !t.widths.is_empty()
            && (t.widths.len() != cols || !t.widths.iter().all(|w| w.is_finite() && *w > 0.0))
        {
            out.push(format!("{tag}: table {} widths {:?}", n.id, t.widths));
        }
        let shares = t.shares();
        let sum: f32 = shares.iter().sum();
        if (sum - 1.0).abs() > 1e-3 {
            out.push(format!("{tag}: table {} shares add up to {sum}", n.id));
        }
        if !t.heights.is_empty()
            && (t.heights.len() != rows || !t.heights.iter().all(|h| h.is_finite() && *h > 0.0))
        {
            out.push(format!("{tag}: table {} heights {:?}", n.id, t.heights));
        }
        let row_shares = t.row_shares();
        let row_sum: f32 = row_shares.iter().sum();
        if (row_sum - 1.0).abs() > 1e-3 {
            out.push(format!("{tag}: table {} rows add up to {row_sum}", n.id));
        }
        // Every row and column can be seen and pointed at: the rows (a total row under them
        // one average row more) share the room under the header.
        let cells_h = n.size[1] - NOTE_HEAD - 1.5 * TABLE_PAD;
        let data_h = cells_h * rows as f32 / (rows + usize::from(t.total.is_some())) as f32;
        let row_h = row_shares.iter().fold(f32::MAX, |m, s| m.min(s * data_h));
        if row_h < TABLE_ROW_H / 2.0 - 0.01 {
            out.push(format!("{tag}: table {} rows {row_h} high", n.id));
        }
        if !t.aligns.is_empty() && t.aligns.len() != cols {
            out.push(format!(
                "{tag}: table {} has {} column alignments",
                n.id,
                t.aligns.len()
            ));
        }
        // Joined cells inside the table, two cells or more, none over another.
        for (i, m) in t.merges.iter().enumerate() {
            let [r0, c0, r1, c1] = m.range();
            let overlaps = t.merges[..i].iter().any(|o| {
                let [a0, b0, a1, b1] = o.range();
                r0 <= a1 && a0 <= r1 && c0 <= b1 && b0 <= c1
            });
            if r1 >= rows || c1 >= cols || m.rows * m.cols < 2 || overlaps {
                out.push(format!("{tag}: table {} joins {:?}", n.id, m.range()));
            }
        }
        if t.sides.iter().any(|s| s.r >= rows || s.c >= cols)
            || !t.sides.is_sorted_by_key(|s| (s.r, s.c))
        {
            out.push(format!("{tag}: table {} aligns {:?}", n.id, t.sides));
        }
        if t.fills.iter().any(|f| f.r >= rows || f.c >= cols) {
            out.push(format!("{tag}: table {} colours a cell outside it", n.id));
        }
        let inner = n.size[0] - 2.0 * TABLE_PAD;
        let narrowest = shares.iter().map(|s| s * inner).fold(f32::MAX, f32::min);
        if narrowest < TABLE_COL_MIN - 0.01 {
            out.push(format!("{tag}: table {} column {narrowest} wide", n.id));
        }
    }
    if app.canvas_shot.is_none() && app.shooting {
        out.push(format!(
            "{tag}: overlays hidden with no picture being taken"
        ));
    }
    out
}

/// One cell as a spreadsheet's clipboard holds it.
fn random_cell(rng: &mut Rng) -> String {
    match rng.below(14) {
        0 => String::new(),
        1 => "=SUM(A1:A3)".into(),
        2 => "\"따옴표 \"\"안\"\" 글\"".into(),
        3 => "\"두 줄\n셀\"".into(),
        4 if rng.below(40) == 0 => "가".repeat(1990 + rng.below(30)),
        5 => "-12.5".into(),
        6 => "🎨 emoji | pipe".into(),
        7 => "  앞뒤 공백  ".into(),
        8 => "@mention".into(),
        9 => "\"탭\t든 셀\"".into(),
        10 => "1,234".into(),
        11 => "제어\u{7}글자".into(),
        _ => format!("값{}", rng.below(1000)),
    }
}

/// A range copied from a spreadsheet: tab-separated rows, often with a last line break.
fn random_range(rng: &mut Rng) -> String {
    let most_rows = if rng.below(12) == 0 { 60 } else { 4 };
    let most_cols = if rng.below(12) == 0 { 30 } else { 4 };
    let rows = 1 + rng.below(most_rows);
    let cols = 1 + rng.below(most_cols);
    let mut out = String::new();
    for r in 0..rows {
        for c in 0..cols {
            if c > 0 {
                out.push('\t');
            }
            out.push_str(&random_cell(rng));
        }
        if r + 1 < rows || rng.coin() {
            out.push_str(if rng.coin() { "\r\n" } else { "\n" });
        }
    }
    out
}

/// A cell as the table keeps a pasted one (the spec `NoteTable::paste` follows): its lines
/// kept (a CR, alone or before a LF, one line break), a tab a space, other control
/// characters out, each line without the spaces it ends in, no empty lines at the end.
fn kept_cell(cell: &str) -> String {
    let mut chars: Vec<char> = Vec::new();
    let mut it = cell.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                chars.push('\n');
            }
            '\t' => chars.push(' '),
            '\n' => chars.push('\n'),
            c if c.is_control() => {}
            c => chars.push(c),
        }
    }
    let one: String = chars
        .into_iter()
        .take(crate::node::TABLE_CELL_MAX)
        .collect();
    let lines: Vec<&str> = one.split('\n').map(str::trim_end).collect();
    let mut out = lines.join("\n");
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

/// Takes a note out as the canvas's delete does.
fn delete_note(app: &mut App, id: usize) {
    app.delete_note(id);
}

fn random_table_op(rng: &mut Rng) -> crate::state::TableOp {
    use crate::state::TableOp;
    *rng.pick(&[
        TableOp::RowAbove,
        TableOp::RowBelow,
        TableOp::ColLeft,
        TableOp::ColRight,
        TableOp::DelRow,
        TableOp::DelCol,
    ])
}

/// Whether note `id` is drawn whole in the canvas, zoomed in enough for its text.
fn on_screen(app: &App, id: usize) -> bool {
    let (Some(n), Some(c)) = (app.notes.iter().find(|n| n.id == id), app.central_rect) else {
        return false;
    };
    let z = app.zoom;
    let [x0, y0] = [app.canvas[0] + n.pos[0] * z, app.canvas[1] + n.pos[1] * z];
    let [x1, y1] = [x0 + n.size[0] * z, y0 + n.size[1] * z];
    z >= crate::node::LAYOUT_ZOOM_FLOOR && x0 > c[0] && y0 > c[1] && x1 < c[2] && y1 < c[3]
}

fn table_dims(app: &App, id: usize) -> (usize, usize) {
    app.notes
        .iter()
        .find(|n| n.id == id)
        .and_then(|n| n.table.as_ref())
        .map_or((0, 0), |t| (t.rows.len(), t.cols()))
}

/// 10,000 random operations on the text boxes, tables and picture notes of a live app: as
/// the canvas menu, the cell menu, pasting a spreadsheet range, undo and redo, deleting,
/// saving and opening do them, with the canvas drawn every few steps.
#[test]
fn qc_canvas_items_ten_thousand_ops() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = test_app(&ctx);
    let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1100.0, 700.0));
    let draw = |app: &mut App, frame: &mut eframe::Frame| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let _ = crate::theme::test_pass(&ctx, input, |ctx| App::update(app, ctx, frame));
    };
    draw(&mut app, &mut frame);
    let mut rng = Rng::new(0x7AB1E5 ^ base());
    let mut fails = Vec::new();
    let mut seen = [0usize; 16];
    for step in 0..10_000 {
        let tag = format!("items step {step}");
        let tables: Vec<usize> = app
            .notes
            .iter()
            .filter(|n| n.is_table())
            .map(|n| n.id)
            .collect();
        let before = app.notes.clone();
        let pos = [rng.f(-300.0, 1200.0), rng.f(-200.0, 800.0)];
        let mut check_undo = false;
        let kind = rng.below(15);
        match kind {
            0 => {
                app.add_text_box(Some(pos));
                check_undo = true;
            }
            1 => {
                let cols = *rng.pick(&[0, 1, 2, 3, 5, 8, 26, 40]);
                let rows = *rng.pick(&[0, 1, 2, 3, 8, 30, 200, 250]);
                let id = app.add_table_note(Some(pos), cols, rows);
                let (r, c) = table_dims(&app, id);
                if (r, c) != (rows.clamp(1, 200), cols.clamp(1, 26)) {
                    fails.push(format!("{tag}: asked {cols}x{rows}, made {c}x{r}"));
                }
                check_undo = true;
            }
            2..=4 if !tables.is_empty() => {
                let id = tables[rng.below(tables.len())];
                let (rows, cols) = table_dims(&app, id);
                let at = [rng.below(rows + 2), rng.below(cols + 2)];
                let op = random_table_op(&mut rng);
                app.table_op(id, at, op);
                let (r2, c2) = table_dims(&app, id);
                use crate::state::TableOp;
                let want = match op {
                    TableOp::RowAbove | TableOp::RowBelow => ((rows + 1).min(200), cols),
                    TableOp::ColLeft | TableOp::ColRight => (rows, (cols + 1).min(26)),
                    TableOp::DelRow => (rows.saturating_sub(1).max(1), cols),
                    TableOp::DelCol => (rows, cols.saturating_sub(1).max(1)),
                };
                if (r2, c2) != want {
                    fails.push(format!(
                        "{tag}: {op:?} at {at:?} on {rows}x{cols} gave {r2}x{c2}"
                    ));
                }
                check_undo = true;
            }
            5 | 6 if !tables.is_empty() => {
                let id = tables[rng.below(tables.len())];
                let (rows, cols) = table_dims(&app, id);
                let (r, c) = (rng.below(rows + 1), rng.below(cols + 1));
                let text = random_range(&mut rng);
                let cells = crate::node::parse_tsv(&text);
                let old = app
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.table.clone())
                    .unwrap();
                app.paste_into_table(id, r, c, &text);
                let t = app
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.table.clone())
                    .unwrap();
                for (i, line) in cells.iter().enumerate() {
                    for (j, cell) in line.iter().enumerate() {
                        if let Some(got) = t.rows.get(r + i).and_then(|row| row.get(c + j))
                            && *got != kept_cell(cell)
                        {
                            fails.push(format!(
                                "{tag}: pasted cell ({},{}) is {got:?}",
                                r + i,
                                c + j
                            ));
                        }
                    }
                }
                // What is outside the pasted range is as it was.
                for (i, row) in old.rows.iter().enumerate() {
                    for (j, cell) in row.iter().enumerate() {
                        let inside = i >= r
                            && i < r + cells.len()
                            && j >= c
                            && cells.get(i - r).is_some_and(|l| j - c < l.len());
                        if !inside && t.rows[i][j] != *cell {
                            fails.push(format!("{tag}: paste changed cell ({i},{j}) outside it"));
                        }
                    }
                }
                check_undo = true;
            }
            7 => app.undo(),
            8 => app.redo(),
            9 if !app.notes.is_empty() => {
                let id = app.notes[rng.below(app.notes.len())].id;
                delete_note(&mut app, id);
                check_undo = true;
            }
            10 => {
                // Saved and opened again: the same notes, nothing being typed in.
                let json = app.snapshot().to_json().unwrap();
                let back = crate::store::StoredDoc::from_json(&json).unwrap();
                app.apply_doc(back);
                if app.notes != before {
                    fails.push(format!("{tag}: notes changed through saving and opening"));
                }
                if app.note_cell.is_some() {
                    fails.push(format!("{tag}: a cell is typed in after opening"));
                }
            }
            11 if !tables.is_empty() => {
                // Copied out for a spreadsheet and pasted back: the same cells.
                let id = tables[rng.below(tables.len())];
                let t = app
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.table.clone())
                    .unwrap();
                // The mark a formula-like cell is written with comes off again (12-24, B2).
                let back = crate::node::parse_tsv(&t.to_tsv());
                if back != t.rows {
                    fails.push(format!(
                        "{tag}: table {}x{} copied and pasted back is {}x{}",
                        t.cols(),
                        t.rows.len(),
                        back.first().map_or(0, Vec::len),
                        back.len()
                    ));
                }
                let md = t.to_markdown();
                if md.lines().count() != t.rows.len() + 1 {
                    fails.push(format!("{tag}: Markdown has {} lines", md.lines().count()));
                }
            }
            12 if !tables.is_empty() => {
                // A click on a cell, maybe one an undo has since taken away.
                let id = tables[rng.below(tables.len())];
                let (rows, cols) = table_dims(&app, id);
                app.note_cell = Some((id, rng.below(rows + 3), rng.below(cols + 3)));
                app.note_cell_focus = true;
                draw(&mut app, &mut frame);
                // A table drawn in full lets go of a cell it does not have.
                if let Some((cid, r, c)) = app.note_cell {
                    let (rows, cols) = table_dims(&app, cid);
                    if (r >= rows || c >= cols) && on_screen(&app, cid) {
                        fails.push(format!("{tag}: cell ({r},{c}) typed in on {rows}x{cols}"));
                    }
                }
            }
            13 => {
                let w = 1 + rng.below(80);
                let h = 1 + rng.below(60);
                let img = egui::ColorImage::filled(
                    [w, h],
                    egui::Color32::from_rgb(rng.below(255) as u8, 90, 200),
                );
                if app.paste_image_note(&img, Some(pos)).is_none() {
                    fails.push(format!(
                        "{tag}: a pasted picture was not kept: {}",
                        app.status
                    ));
                }
                check_undo = true;
            }
            _ => {
                app.zoom = *rng.pick(&[0.15_f32, 0.3, 0.5, 1.0, 1.7, 3.0]);
                app.canvas = [rng.f(-800.0, 800.0), rng.f(-600.0, 600.0)];
            }
        }
        seen[kind] += 1;
        // A change made one undo step: undo gives back the notes before it, redo the after.
        if check_undo && app.notes != before && rng.below(3) == 0 {
            let after = app.notes.clone();
            app.undo();
            if app.notes != before {
                fails.push(format!(
                    "{tag}: undo of step kind {kind} did not give the notes back"
                ));
            }
            app.redo();
            if app.notes != after {
                fails.push(format!(
                    "{tag}: redo of step kind {kind} did not bring it back"
                ));
            }
            seen[15] += 1;
        }
        // Not too many: the undo copies grow with every table.
        while app.notes.len() > 12 {
            let id = app.notes[0].id;
            delete_note(&mut app, id);
        }
        if step % 20 == 19 {
            draw(&mut app, &mut frame);
        }
        fails.extend(app_fails(&tag, &app));
        fails.extend(item_fails(&tag, &app));
        if fails.len() > 50 {
            break;
        }
    }
    if std::env::var("QC_STATS").is_ok() {
        eprintln!(
            "QC items: text {} · table {} · table op {} · paste {} · undo {} · redo {} · delete {} · save+open {} · copy {} · cell {} · picture {} · view {} · undo checks {}",
            seen[0],
            seen[1],
            seen[2] + seen[3] + seen[4],
            seen[5] + seen[6],
            seen[7],
            seen[8],
            seen[9],
            seen[10],
            seen[11],
            seen[12],
            seen[13],
            seen[14],
            seen[15]
        );
    }
    report("canvas items", fails);
}
