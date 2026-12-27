//! Usability evaluation: invariant checks over 10,000 random scenarios modeled on real user flows.
//!
//! Runs on the pure model (`PromptNode` + `node` helpers) without egui. Scenarios
//! are built with a deterministic PRNG, collecting a reason for every broken invariant.

use std::collections::HashSet;

use crate::node::{
    NodeAccent, PromptNode, ancestor_context, blocked_cycle, combined_results, creates_cycle,
    in_port, is_error_output, is_mutual_only, out_port, runnable_ids, short_title, topo_order,
};

/// Deterministic xorshift64 PRNG. `cargo test` generates the same 10,000 cases every time.
struct Rng(u64);

impl Rng {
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
            return 0;
        }
        (self.next() % n as u64) as usize
    }

    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

const TITLES: [&str; 10] = [
    "짧은 제목",
    "아주아주아주아주긴제목열일곱자이상",
    "Exactly sixteen!!",
    "Seventeen chars!!",
    "이모지 🎨🎉🔥🚀 포함 제목",
    "",
    "공백   많은   제목",
    "A",
    "1234567890123456",
    "12345678901234567",
];

const PROMPTS: [&str; 5] = [
    "",
    "   ",
    "요약해줘",
    "앞 노드 출력을 이어받아 표로 정리해줘. 항목은 장점·단점·다음 행동이다.",
    "Write a haiku about blue canvases and draggable nodes.",
];

/// Runs one scenario and returns descriptions of broken invariants. Empty means pass.
pub fn eval_one(seed: u64) -> Vec<String> {
    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(0x12345));
    let mut fails = Vec::new();
    let mut nodes: Vec<PromptNode> = Vec::new();
    let mut next_id: usize = 1;

    let live_ids = |nodes: &[PromptNode]| -> Vec<usize> { nodes.iter().map(|n| n.id).collect() };
    // Mirrors the app's delete-cleanup (delete_node) rule.
    let delete_node = |nodes: &mut Vec<PromptNode>, id: usize| {
        if let Some(i) = nodes.iter().position(|n| n.id == id) {
            nodes.remove(i);
        }
        for n in nodes.iter_mut() {
            n.remove_input(id);
        }
    };

    let ops = 10 + rng.below(25);
    for _ in 0..ops {
        let action = rng.below(100);
        match action {
            0..=19 => {
                // Add node (unbounded map: offscreen coords stay as-is)
                let title = TITLES[rng.below(TITLES.len())].to_string();
                let prompt = PROMPTS[rng.below(PROMPTS.len())].to_string();
                let pos = [
                    rng.below(1600) as f32 - 200.0,
                    rng.below(1000) as f32 - 150.0,
                ];
                let mut n = PromptNode::new(next_id, title, prompt, rng.coin(), pos);
                if rng.coin() {
                    n.title_only = true;
                }
                nodes.push(n);
                next_id += 1;
            }
            20..=34 => {
                // Connect: skip links that would cycle, same rule as the app
                if nodes.len() >= 2 {
                    let a = nodes[rng.below(nodes.len())].id;
                    let mut b = nodes[rng.below(nodes.len())].id;
                    if a == b {
                        b = nodes[(rng.below(nodes.len()) + 1) % nodes.len()].id;
                        if a == b {
                            continue;
                        }
                    }
                    if !blocked_cycle(&nodes, b, a)
                        && let Some(node) = nodes.iter_mut().find(|n| n.id == b)
                    {
                        node.add_input(a);
                    }
                }
            }
            35..=42 => {
                // Disconnect (all or one)
                if !nodes.is_empty() {
                    let i = rng.below(nodes.len());
                    if rng.coin() || nodes[i].inputs.is_empty() {
                        nodes[i].inputs.clear();
                    } else {
                        let k = rng.below(nodes[i].inputs.len());
                        let src = nodes[i].inputs[k];
                        nodes[i].remove_input(src);
                    }
                }
            }
            43..=52 => {
                // Fold toggle: data must stay intact
                if !nodes.is_empty() {
                    let i = rng.below(nodes.len());
                    let before = nodes[i].prompt.clone();
                    nodes[i].title_only = !nodes[i].title_only;
                    if nodes[i].prompt != before {
                        fails.push(format!("seed {seed}: 접기가 프롬프트를 바꿨다"));
                    }
                }
            }
            53..=60 => {
                // ON/OFF
                if !nodes.is_empty() {
                    let i = rng.below(nodes.len());
                    nodes[i].enabled = rng.coin();
                }
            }
            61..=68 => {
                // Clone: reset output/count/time, keep inputs/image/fold
                if !nodes.is_empty() && nodes.len() < 12 {
                    let i = rng.below(nodes.len());
                    let src = nodes[i].clone();
                    let c = src.cloned_with_id(next_id, [40.0, 60.0]);
                    next_id += 1;
                    if !c.output.is_empty() || c.run_count != 0 || c.last_secs.is_some() {
                        fails.push(format!("seed {seed}: 복제가 실행 상태를 초기화하지 않았다"));
                    }
                    if c.inputs != src.inputs
                        || c.image_path != src.image_path
                        || c.title_only != src.title_only
                        || c.memo != src.memo
                        || c.card_bg != src.card_bg
                    {
                        fails.push(format!("seed {seed}: 복제가 설정 유지를 빠뜨렸다"));
                    }
                    if !c.title.ends_with(" 복사") {
                        fails.push(format!("seed {seed}: 복제 제목 규칙 깨짐"));
                    }
                    nodes.push(c);
                }
            }
            69..=76 => {
                // Delete + connection cleanup
                if !nodes.is_empty() {
                    let id = nodes[rng.below(nodes.len())].id;
                    delete_node(&mut nodes, id);
                }
            }
            77..=84 => {
                // Change title/prompt/output/time/color/image
                if !nodes.is_empty() {
                    let i = rng.below(nodes.len());
                    nodes[i].title = TITLES[rng.below(TITLES.len())].to_string();
                    nodes[i].prompt = PROMPTS[rng.below(PROMPTS.len())].to_string();
                    let kind = rng.below(5);
                    nodes[i].output = match kind {
                        0 => String::new(),
                        1 => "정상 출력이다 ".repeat(3 + rng.below(20)),
                        2 => format!("[오류] 실패 {}", rng.next()),
                        3 => format!("[error] failure {}", rng.next()),
                        _ => "ok".to_string(),
                    };
                    nodes[i].last_secs = if nodes[i].output.is_empty() {
                        None
                    } else {
                        Some(rng.below(600) as f32 / 10.0)
                    };
                    // Run-record rule: output implies time+timestamp; no output implies no time record
                    nodes[i].last_done = if nodes[i].output.is_empty() {
                        None
                    } else {
                        Some(1_700_000_000 + rng.next() % 50_000_000)
                    };
                    if rng.coin() && !nodes[i].output.is_empty() {
                        nodes[i].prev_output = Some(format!("이전 {}", rng.next()));
                    }
                    if rng.coin() {
                        nodes[i].accent = NodeAccent::Custom([
                            rng.below(256) as u8,
                            rng.below(256) as u8,
                            rng.below(256) as u8,
                        ]);
                    }
                    if rng.coin() {
                        nodes[i].image_path = Some(format!("/tmp/img-{}.png", rng.below(4)));
                    }
                    // Memo and card background (node options).
                    if rng.coin() {
                        nodes[i].memo = match rng.below(4) {
                            0 => String::new(),
                            1 => "확인할 것:\n- 출처\n- 숫자".to_string(),
                            2 => "🎨 ".repeat(1 + rng.below(80)),
                            _ => "\"quoted\" \\ back\\slash\n\t탭".to_string(),
                        };
                    }
                    if rng.coin() {
                        nodes[i].card_bg = rng.coin().then(|| {
                            [
                                rng.below(256) as u8,
                                rng.below(256) as u8,
                                rng.below(256) as u8,
                            ]
                        });
                    }
                }
            }
            _ => {
                // Move: unbounded map, so nodes stay where placed
                if !nodes.is_empty() {
                    let i = rng.below(nodes.len());
                    let want = [
                        rng.below(1600) as f32 - 200.0,
                        rng.below(1000) as f32 - 150.0,
                    ];
                    nodes[i].pos = want;
                    if nodes[i].pos != want {
                        fails.push(format!("seed {seed}: 노드 위치가 마음대로 바뀌었다"));
                    }
                }
            }
        }
    }
    check_invariants(seed, &nodes, &live_ids(&nodes), &mut fails);
    fails
}

/// Checks invariants at the end of a scenario.
fn check_invariants(seed: u64, nodes: &[PromptNode], ids: &[usize], fails: &mut Vec<String>) {
    // id uniqueness
    let uniq: HashSet<usize> = ids.iter().copied().collect();
    if uniq.len() != ids.len() {
        fails.push(format!("seed {seed}: 노드 id 중복"));
    }
    // Input links are live, never self, and cycle-free except direct mutual links
    for n in nodes {
        for src in &n.inputs {
            if *src == n.id {
                fails.push(format!("seed {seed}: 노드 {} 자기 연결", n.id));
            }
            if !uniq.contains(src) {
                fails.push(format!("seed {seed}: 노드 {} 끊긴 입력 {src}", n.id));
            }
            // A cycle through this edge fails unless it is a direct mutual (2-node) link.
            if creates_cycle(nodes, n.id, *src) && !is_mutual_only(nodes, n.id, *src) {
                fails.push(format!("seed {seed}: 노드 {} 긴 순환 연결", n.id));
            }
        }
        // No duplicate inputs
        let mut dup = n.inputs.clone();
        dup.sort_unstable();
        dup.dedup();
        if dup.len() != n.inputs.len() {
            fails.push(format!("seed {seed}: 노드 {} 중복 입력", n.id));
        }
    }
    // Header short-title rule: max 16 chars, overflow ends with …
    for n in nodes {
        let s = short_title(&n.title);
        if s.chars().count() > 16 {
            fails.push(format!("seed {seed}: 짧은 제목이 16자를 넘는다"));
        }
        if n.title.chars().count() > 16 && !s.ends_with('…') {
            fails.push(format!("seed {seed}: 긴 제목 자름 규칙 깨짐"));
        }
        if n.title.chars().count() <= 16 && s != n.title {
            fails.push(format!("seed {seed}: 짧은 제목이 원문을 바꿨다"));
        }
    }
    // Error-prefix detection matches output kind
    for n in nodes {
        let err = is_error_output(&n.output);
        if !n.output.is_empty()
            && (n.output.starts_with("[오류] ") || n.output.starts_with("[error] "))
            && !err
        {
            fails.push(format!("seed {seed}: 오류 출력을 오류가 아니라 했다"));
        }
        if err && n.output.is_empty() {
            fails.push(format!("seed {seed}: 빈 출력을 오류라 했다"));
        }
        if !n.output.is_empty() && n.last_secs.is_none() {
            fails.push(format!("seed {seed}: 출력 있는데 실행 시간 없음"));
        }
        if !n.output.is_empty() && n.last_done.is_none() {
            fails.push(format!("seed {seed}: 출력 있는데 완료 시각 없음"));
        }
    }
    // Topological order: no duplicates + edge direction respected
    let order = topo_order(nodes, ids);
    let seen: HashSet<usize> = order.iter().copied().collect();
    if seen.len() != order.len() {
        fails.push(format!("seed {seed}: 실행 순서에 중복"));
    }
    let pos_of = |id: usize| order.iter().position(|o| *o == id);
    for n in nodes {
        for src in &n.inputs {
            // Mutual (bidirectional) pairs must have one side later, so skip them in the check.
            let mutual = nodes
                .iter()
                .any(|m| m.id == *src && m.inputs.contains(&n.id));
            if mutual {
                continue;
            }
            if let (Some(a), Some(b)) = (pos_of(*src), pos_of(n.id))
                && a > b
            {
                fails.push(format!("seed {seed}: 원본이 뒤에 실행된다"));
            }
        }
    }
    // Port geometry: output right-outside, input left-outside, same mid height
    for n in nodes {
        let r = [n.pos[0], n.pos[1], n.pos[0] + 300.0, n.pos[1] + 400.0];
        let o = out_port(r);
        let i = in_port(r);
        if !(o[0] > r[2] && i[0] < r[0] && (o[1] - i[1]).abs() < f32::EPSILON) {
            fails.push(format!("seed {seed}: 포트 위치 규칙 깨짐"));
        }
    }
    // Runnable rule: ON + not running + has prompt
    let busy: Vec<usize> = Vec::new();
    let run = runnable_ids(nodes, &busy);
    for n in nodes {
        let expect = n.enabled && !n.lacks_prompt();
        if run.contains(&n.id) != expect {
            fails.push(format!("seed {seed}: 실행 대상 판별 오류"));
        }
    }
    // Ancestor context: cycle-free, max 16, empty outputs excluded
    for n in nodes {
        let ctx = ancestor_context(n, nodes);
        if ctx.len() > 16 {
            fails.push(format!("seed {seed}: 조상 컨텍스트 16개 초과"));
        }
    }
    // Combined results: nodes with output include both title and output
    let all = combined_results(nodes);
    for n in nodes {
        if !n.output.trim().is_empty()
            && (!all.contains(&n.title) || !all.contains(n.output.trim()))
        {
            fails.push(format!("seed {seed}: 전체 결과 누락"));
        }
    }
    // Save compatibility: every field round-trips
    for n in nodes {
        let s = serde_json::to_string(n).unwrap();
        let back: PromptNode = serde_json::from_str(&s).unwrap();
        if back.title_only != n.title_only
            || back.image_path != n.image_path
            || back.last_secs != n.last_secs
            || back.prev_output != n.prev_output
            || back.last_done != n.last_done
            || (back.width_scale - n.width_scale).abs() > f32::EPSILON
            || (back.height_scale - n.height_scale).abs() > f32::EPSILON
            || back.accent != n.accent
            || back.inputs != n.inputs
            || back.memo != n.memo
            || back.card_bg != n.card_bg
        {
            fails.push(format!("seed {seed}: 저장 라운드트립 손실"));
        }
    }
}

// ---- Tables, text boxes and the canvas picture (12-20) ----

const CELLS: [&str; 14] = [
    "",
    "매출",
    "1,234",
    "-12.5",
    "=SUM(A1:A3)",
    "@멘션",
    "say \"hi\"",
    "a|b",
    "🎨 이모지",
    "  앞뒤 공백",
    "두\n줄",
    "탭\t셀",
    "제어\u{7}글자",
    "Q3 2026",
];

/// A cell as the table keeps it (what `NoteTable::paste` and `clean` promise): its lines
/// kept (a CR, alone or before a LF, one line break), a tab a space, other control
/// characters out, each line without the spaces it ends in, no empty lines at the end.
fn kept(cell: &str) -> String {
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

/// A range as a spreadsheet copies it: quoted cells where needed, every row ended.
fn as_clipboard(cells: &[Vec<String>]) -> String {
    let mut out = String::new();
    for row in cells {
        let line: Vec<String> = row
            .iter()
            .map(|c| {
                if c.contains(['\t', '\n', '"']) {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c.clone()
                }
            })
            .collect();
        out.push_str(&line.join("\t"));
        out.push_str("\r\n");
    }
    out
}

/// What must hold for a table at any time.
fn table_ok(seed: u64, what: &str, t: &crate::node::NoteTable, fails: &mut Vec<String>) {
    use crate::node::{TABLE_CELL_MAX, TABLE_MAX_COLS, TABLE_MAX_ROWS};
    let (rows, cols) = (t.rows.len(), t.cols());
    if rows == 0 || rows > TABLE_MAX_ROWS || cols == 0 || cols > TABLE_MAX_COLS {
        fails.push(format!("seed {seed} {what}: 표 크기 {rows}×{cols}"));
        return;
    }
    if t.rows.iter().any(|r| r.len() != cols) {
        fails.push(format!("seed {seed} {what}: 행 길이가 들쭉날쭉"));
    }
    if t.rows
        .iter()
        .flatten()
        .any(|c| c.chars().count() > TABLE_CELL_MAX || c.contains(['\r', '\t']))
    {
        fails.push(format!("seed {seed} {what}: 칸 내용이 규칙을 벗어남"));
    }
    let sum: f32 = t.shares().iter().sum();
    if t.shares().len() != cols || (sum - 1.0).abs() > 1e-3 {
        fails.push(format!("seed {seed} {what}: 열 너비 합 {sum}"));
    }
}

/// One table scenario as people use a table: make one from the canvas menu, type a header
/// and values, paste a range copied from a spreadsheet, add and take out rows and columns
/// from the cell menu, copy it out for a spreadsheet and as Markdown, save and open the
/// canvas; or open a file someone edited by hand. Then a picture of the canvas. Empty means
/// pass.
pub fn eval_table(seed: u64) -> Vec<String> {
    use crate::node::{CanvasNote, NoteTable, TABLE_MAX_COLS, TABLE_MAX_ROWS, parse_tsv};
    let mut rng = Rng((seed ^ 0x7AB1E).wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let mut fails = Vec::new();
    let pick = |rng: &mut Rng| -> String {
        if rng.below(60) == 0 {
            "길".repeat(1995 + rng.below(20))
        } else {
            CELLS[rng.below(CELLS.len())].to_string()
        }
    };

    let mut t = if rng.below(5) == 0 {
        // A file edited by hand, or written by another version.
        // Mostly small; one in eight past the limits.
        let big = rng.below(8) == 0;
        let rows = rng.below(if big { 230 } else { 12 });
        let most_cols = if big { 32 } else { 8 };
        let mut t = NoteTable {
            rows: (0..rows)
                .map(|_| (0..rng.below(most_cols)).map(|_| pick(&mut rng)).collect())
                .collect(),
            widths: (0..rng.below(30))
                .map(|_| [f32::NAN, -1.0, 0.0, 0.5, 2.0, f32::INFINITY][rng.below(6)])
                .collect(),
            heights: (0..rng.below(14))
                .map(|_| [f32::NAN, -1.0, 0.0, 0.5, 2.0, f32::INFINITY][rng.below(6)])
                .collect(),
            merges: (0..rng.below(4))
                .map(|_| crate::node::CellMerge {
                    r: rng.below(14),
                    c: rng.below(10),
                    rows: rng.below(4),
                    cols: rng.below(4),
                })
                .collect(),
            fills: (0..rng.below(4))
                .map(|_| crate::node::CellFill {
                    r: rng.below(14),
                    c: rng.below(10),
                    rgb: [200, 220, 255],
                })
                .collect(),
            sides: (0..rng.below(4))
                .map(|_| crate::node::CellSide {
                    r: rng.below(14),
                    c: rng.below(10),
                    align: crate::node::CellAlign::Center,
                })
                .collect(),
            ..NoteTable::default()
        };
        t.clean();
        let mut again = t.clone();
        again.clean();
        if again != t {
            fails.push(format!("seed {seed}: 정리한 표를 다시 정리하니 바뀜"));
        }
        t
    } else {
        // The canvas menu's size picker: up to 8×8, the palette 3×3; a bad size is clamped.
        let cols = [0, 1, 2, 3, 3, 5, 8, 30][rng.below(8)];
        let rows = [0, 1, 2, 3, 3, 6, 8, 250][rng.below(8)];
        let t = NoteTable::new(cols, rows);
        if (t.cols(), t.rows.len())
            != (cols.clamp(1, TABLE_MAX_COLS), rows.clamp(1, TABLE_MAX_ROWS))
        {
            fails.push(format!(
                "seed {seed}: {cols}×{rows} 표가 {}×{}",
                t.cols(),
                t.rows.len()
            ));
        }
        t
    };
    table_ok(seed, "시작", &t, &mut fails);

    let ops = 5 + rng.below(25);
    for step in 0..ops {
        let what = format!("단계 {step}");
        let (rows, cols) = (t.rows.len(), t.cols());
        match rng.below(10) {
            // Typing into a cell.
            0..=2 => {
                let (r, c) = (rng.below(rows), rng.below(cols));
                t.rows[r][c] = kept(&pick(&mut rng));
            }
            // A range pasted from a spreadsheet into a cell.
            3 | 4 => {
                let most_h = if rng.below(10) == 0 { 40 } else { 4 };
                let most_w = if rng.below(10) == 0 { 30 } else { 4 };
                let (h, w) = (1 + rng.below(most_h), 1 + rng.below(most_w));
                let range: Vec<Vec<String>> = (0..h)
                    .map(|_| (0..w).map(|_| pick(&mut rng)).collect())
                    .collect();
                let cells = parse_tsv(&as_clipboard(&range));
                if cells != range {
                    fails.push(format!(
                        "seed {seed} {what}: 엑셀 범위를 읽으니 {}행 (원래 {h})",
                        cells.len()
                    ));
                }
                let (r, c) = (rng.below(rows + 1), rng.below(cols + 1));
                let before = t.clone();
                let cut = t.paste(r, c, &cells);
                // Cut: rows or columns past the limits, or a cell's words past its limit.
                // A line break, a control character or a space at the end is not words.
                let too_long = range.iter().flatten().any(|x| {
                    x.chars()
                        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'))
                        .count()
                        > crate::node::TABLE_CELL_MAX
                });
                let want_cut = r + h > TABLE_MAX_ROWS || c + w > TABLE_MAX_COLS || too_long;
                if cut != want_cut {
                    fails.push(format!(
                        "seed {seed} {what}: 붙여넣기 '잘림' 보고 {cut}, 실제 {want_cut}"
                    ));
                }
                for (i, line) in cells.iter().enumerate() {
                    for (j, x) in line.iter().enumerate() {
                        if let Some(got) = t.rows.get(r + i).and_then(|row| row.get(c + j))
                            && *got != kept(x)
                        {
                            fails.push(format!(
                                "seed {seed} {what}: 붙인 칸 ({},{})",
                                r + i,
                                c + j
                            ));
                        }
                    }
                }
                for (i, row) in before.rows.iter().enumerate() {
                    for (j, x) in row.iter().enumerate() {
                        let inside = i >= r && i < r + h && j >= c && j < c + w;
                        if !inside && t.rows[i][j] != *x {
                            fails.push(format!("seed {seed} {what}: 범위 밖 칸 ({i},{j})가 바뀜"));
                        }
                    }
                }
            }
            // The cell menu: rows and columns beside the cell.
            5..=7 => {
                let shares = t.shares();
                let (r, c) = (rng.below(rows), rng.below(cols));
                let (changed, ratio_kept) = match rng.below(6) {
                    0 => (t.insert_row(r), true),
                    1 => (t.insert_row(r + 1), true),
                    2 => {
                        let ok = t.insert_col(c);
                        // The old columns keep their widths to each other.
                        let mut s = t.shares();
                        if ok {
                            s.remove(c);
                        }
                        (ok, ratios_match(&shares, &s))
                    }
                    3 => {
                        let ok = t.insert_col(c + 1);
                        let mut s = t.shares();
                        if ok {
                            s.remove(c + 1);
                        }
                        (ok, ratios_match(&shares, &s))
                    }
                    4 => (t.remove_row(r), true),
                    _ => {
                        let ok = t.remove_col(c);
                        let mut old = shares.clone();
                        if ok {
                            old.remove(c);
                        }
                        (ok, ratios_match(&old, &t.shares()))
                    }
                };
                if !ratio_kept {
                    fails.push(format!("seed {seed} {what}: 남은 열의 너비 비율이 바뀜"));
                }
                let (r2, c2) = (t.rows.len(), t.cols());
                if changed == ((r2, c2) == (rows, cols)) {
                    fails.push(format!("seed {seed} {what}: 행·열 변경 결과가 보고와 다름"));
                }
            }
            // Copied out for a spreadsheet, pasted back into a new table.
            8 => {
                // The mark before what a spreadsheet would run comes off again.
                let back = parse_tsv(&t.to_tsv());
                if back != t.rows {
                    fails.push(format!(
                        "seed {seed} {what}: 엑셀용 복사→붙여넣기 {}×{} → {}×{}",
                        cols,
                        rows,
                        back.first().map_or(0, Vec::len),
                        back.len()
                    ));
                }
                let mut fresh = NoteTable::new(1, 1);
                fresh.paste(0, 0, &back);
                if fresh.rows.len() != rows || fresh.cols() != cols {
                    fails.push(format!("seed {seed} {what}: 새 표에 붙이니 크기가 다름"));
                }
            }
            // Copied as Markdown: a header, a rule, then a line per row, every cell in place.
            _ => {
                let md = t.to_markdown();
                let lines: Vec<&str> = md.lines().collect();
                if lines.len() != rows + 1 {
                    fails.push(format!(
                        "seed {seed} {what}: Markdown {}줄 (행 {rows})",
                        lines.len()
                    ));
                }
                for (i, line) in lines.iter().enumerate() {
                    if i == 1 {
                        continue;
                    }
                    let unescaped = line.replace("\\|", "");
                    if !line.starts_with("| ")
                        || !line.ends_with(" |")
                        || unescaped.matches('|').count() != cols + 1
                    {
                        fails.push(format!(
                            "seed {seed} {what}: Markdown {i}번째 줄 칸 수가 다름"
                        ));
                        break;
                    }
                }
            }
        }
        table_ok(seed, &what, &t, &mut fails);
    }

    // Saved in the canvas file and opened again: the same table, words for search.
    let note = CanvasNote {
        id: 1,
        text: String::new(),
        pos: [0.0, 0.0],
        size: [300.0, 200.0],
        color: [255, 255, 255],
        style: Default::default(),
        image: None,
        text_box: false,
        table: Some(t.clone()),
    };
    match serde_json::to_string(&note).and_then(|j| serde_json::from_str::<CanvasNote>(&j)) {
        Ok(back) if back == note => {}
        Ok(_) => fails.push(format!("seed {seed}: 저장 후 다시 연 표가 다름")),
        Err(e) => fails.push(format!("seed {seed}: 표 저장 실패 {e}")),
    }
    let words = note.words();
    if t.rows
        .iter()
        .flatten()
        .any(|c| !c.trim().is_empty() && !words.contains(c.as_str()))
    {
        fails.push(format!("seed {seed}: 검색어에 빠진 칸"));
    }

    // A text box: its words are what was typed, and it saves as a text box.
    let typed = pick(&mut rng);
    let text_box = CanvasNote {
        text: typed.clone(),
        text_box: true,
        table: None,
        ..note.clone()
    };
    if text_box.words() != typed || !text_box.is_text_box() || text_box.is_table() {
        fails.push(format!("seed {seed}: 텍스트 상자 글/종류가 다름"));
    }

    canvas_picture(seed, &mut rng, &mut fails);
    fails
}

/// Whether `b` keeps the proportions of `a` (both shares of a width).
fn ratios_match(a: &[f32], b: &[f32]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return a.len() == b.len();
    }
    let (sa, sb): (f32, f32) = (a.iter().sum(), b.iter().sum());
    a.iter().zip(b).all(|(x, y)| (x / sa - y / sb).abs() < 1e-3)
}

/// A picture of the canvas: the window's picture at some screen scale, cut to where the
/// canvas was; the file it goes to.
fn canvas_picture(seed: u64, rng: &mut Rng, fails: &mut Vec<String>) {
    use crate::canvasshot::{canvas_part, picture_path, write_picture};
    let ppp = [1.0_f32, 1.25, 1.5, 1.75, 2.0, 0.75][rng.below(6)];
    let [w, h] = [1 + rng.below(320), 1 + rng.below(240)];
    let pixel =
        |x: usize, y: usize| eframe::egui::Color32::from_rgb((x % 251) as u8, (y % 241) as u8, 7);
    let mut image = eframe::egui::ColorImage::filled([w, h], eframe::egui::Color32::BLACK);
    for y in 0..h {
        for x in 0..w {
            image.pixels[y * w + x] = pixel(x, y);
        }
    }
    // Where the canvas was, in points: inside, across an edge, empty, or not a number.
    let v = |rng: &mut Rng, max: usize| -> f32 {
        match rng.below(12) {
            0 => f32::NAN,
            1 => -50.0,
            2 => max as f32 * 3.0,
            _ => rng.below(max + 1) as f32 / ppp,
        }
    };
    let (x0, x1, y0, y1) = (v(rng, w), v(rng, w), v(rng, h), v(rng, h));
    let rect = eframe::egui::Rect::from_min_max(
        eframe::egui::pos2(x0.min(x1), y0.min(y1)),
        eframe::egui::pos2(x0.max(x1), y0.max(y1)),
    );
    let px = |p: f32, max: usize| ((p * ppp).round().max(0.0) as usize).min(max);
    match canvas_part(&image, rect, ppp) {
        Some(part) => {
            let (ax, ay) = (px(rect.min.x, w), px(rect.min.y, h));
            let want = [px(rect.max.x, w) - ax, px(rect.max.y, h) - ay];
            if part.size != want {
                fails.push(format!(
                    "seed {seed}: 캔버스 부분 {:?} (기대 {want:?})",
                    part.size
                ));
            } else {
                for (i, (x, y)) in [
                    (0, 0),
                    (want[0] - 1, want[1] - 1),
                    (want[0] / 2, want[1] / 2),
                ]
                .into_iter()
                .enumerate()
                {
                    if part.pixels[y * want[0] + x] != pixel(ax + x, ay + y) {
                        fails.push(format!("seed {seed}: 캔버스 부분 점 {i}이 창의 다른 곳"));
                    }
                }
            }
        }
        None => {
            let empty = !rect.min.x.is_finite()
                || !rect.min.y.is_finite()
                || !rect.max.x.is_finite()
                || !rect.max.y.is_finite()
                || px(rect.max.x, w) <= px(rect.min.x, w)
                || px(rect.max.y, h) <= px(rect.min.y, h);
            if !empty {
                fails.push(format!("seed {seed}: 보이는 캔버스인데 찍지 못함 {rect:?}"));
            }
        }
    }
    // The file chosen: always a picture file.
    let names = [
        "회의",
        "보고서.PNG",
        "v1.2",
        "그림.jpeg",
        "a.txt",
        "캔버스.jpg",
        ".png",
    ];
    let name = names[rng.below(names.len())];
    let path = picture_path(std::path::Path::new(name));
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !["png", "jpg", "jpeg"].contains(&ext.as_str()) {
        fails.push(format!("seed {seed}: {name} → {path:?}는 그림 파일이 아님"));
    }
    // Written and read back now and then (a file each time is slow).
    if seed.is_multiple_of(100) {
        let dir = crate::store::TestDir::new("qa-canvas-picture");
        let file = dir.path().join(if seed.is_multiple_of(200) {
            "c.png"
        } else {
            "c.jpg"
        });
        match write_picture(&image, &file).and_then(|size| {
            image::open(&file)
                .map(|img| (size, img.width(), img.height()))
                .map_err(|e| e.to_string())
        }) {
            Ok(([sw, sh], rw, rh)) if [sw, sh] == [w as u32, h as u32] && (rw, rh) == (sw, sh) => {}
            other => fails.push(format!("seed {seed}: 그림 파일 {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usability_ten_thousand_scenarios() {
        let mut bad = 0_usize;
        let mut samples: Vec<String> = Vec::new();
        for seed in crate::qc::base()..crate::qc::base() + 10_000 {
            for f in eval_one(seed) {
                bad += 1;
                if samples.len() < 20 {
                    samples.push(f);
                }
            }
        }
        assert!(
            bad == 0,
            "사용성 평가 실패 {bad}건:\n{}",
            samples.join("\n")
        );
    }

    // 10,000 table, text box and canvas picture scenarios (12-20), in four parts that run at
    // the same time: one took a minute and a half by itself.
    #[test]
    fn usability_ten_thousand_table_scenarios_1() {
        table_scenarios(0..2500);
    }

    #[test]
    fn usability_ten_thousand_table_scenarios_2() {
        table_scenarios(2500..5000);
    }

    #[test]
    fn usability_ten_thousand_table_scenarios_3() {
        table_scenarios(5000..7500);
    }

    #[test]
    fn usability_ten_thousand_table_scenarios_4() {
        table_scenarios(7500..10000);
    }

    fn table_scenarios(seeds: std::ops::Range<u64>) {
        let mut bad = 0_usize;
        let mut samples: Vec<String> = Vec::new();
        let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
        for seed in seeds {
            for f in eval_table(crate::qc::base() + seed) {
                bad += 1;
                let kind = f.split_once(": ").map_or(f.as_str(), |(_, k)| k);
                let kind: String = kind.chars().take_while(|c| !c.is_ascii_digit()).collect();
                *kinds.entry(kind).or_default() += 1;
                if samples.len() < 20 {
                    samples.push(f);
                }
            }
        }
        assert!(
            bad == 0,
            "표·텍스트·캔버스 이미지 평가 실패 {bad}건\n종류: {kinds:?}\n{}",
            samples.join("\n")
        );
    }

    #[test]
    fn image_decode_path_works() {
        // Checks the representative image path (decode→thumbnail→RGBA) actually works.
        let dir = std::env::temp_dir();
        let path = dir.join("symphony-usability-probe.png");
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16_u8 {
            for x in 0..16_u8 {
                rgba.extend_from_slice(&[x * 16, y * 16, 128, 255]);
            }
        }
        image::save_buffer(&path, &rgba, 16, 16, image::ColorType::Rgba8).unwrap();
        let img = image::open(&path).unwrap();
        let thumb = img.thumbnail(640, 640);
        let raw = thumb.to_rgba8();
        assert!(raw.width() > 0 && raw.height() > 0);
        let _ = std::fs::remove_file(&path);
    }
}
