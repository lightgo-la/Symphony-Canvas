//! Thousands of cards on a real provider at once: what the app does while they run, and what
//! can be done with that many results. Not part of the suite:
//!
//! `LIVE_N=5000 LIVE_CAP=32 ANTHROPIC_API_KEY=… cargo test --profile fast -- --ignored
//! live_thousands --nocapture`
//!
//! `LIVE_URL`: a stand-in server instead of the provider (nothing is billed). `LIVE_CAP`: how
//! many calls at once (over the app's own most, to see why there is one). `LIVE_OUT`: where
//! every card's answer is written, to be marked by a script. `LIVE_USD`: the run's spend cap.
use super::*;
use crate::liveai::Kind;
use std::collections::HashMap;
use std::time::Instant;

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn number(name: &str, or: usize) -> usize {
    set(name).and_then(|v| v.parse().ok()).unwrap_or(or)
}

/// Five kinds of question, each with the card's own number in it: an answer that landed on
/// another card, or was cut, can be told.
fn question(i: usize) -> String {
    match i % 5 {
        0 => format!("{i} × 7 + 3을 계산해 답 숫자만 쓰세요."),
        1 => format!(
            "주문번호 {i}의 배송이 하루 늦는다고 알리는 문장을 한 문장으로 쓰세요. 주문번호를 꼭 넣으세요."
        ),
        2 => format!("JSON만 쓰세요: {{\"id\": {i}, \"even\": {i}이 짝수면 true 아니면 false}}"),
        3 => format!(
            "마크다운 표를 쓰세요. 머리글은 이름, 값. 세 줄은 A{i}, B{i}, C{i}이고 값은 1, 2, 3입니다. 표만 쓰세요."
        ),
        _ => format!("코드 K{i}로 시작하는 줄 하나와, 커피의 장점 두 가지를 목록으로 짧게 쓰세요."),
    }
}

fn memory_mb() -> (f64, usize) {
    let id = std::process::id();
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "$p = Get-Process -Id {id}; \"$($p.PrivateMemorySize64) $($p.Threads.Count)\""
            ),
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut its = out.split_whitespace().filter_map(|w| w.parse::<f64>().ok());
    let mb = its.next().unwrap_or(f64::NAN) / 1024.0 / 1024.0;
    (mb, its.next().unwrap_or(0.0) as usize)
}

fn middle(times: &[f64], part: f64) -> f64 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = ((sorted.len() as f64 - 1.0) * part).round();
    sorted
        .get(at.max(0.0) as usize)
        .copied()
        .unwrap_or(f64::NAN)
}

/// The person's key goes to its own provider and nowhere else.
pub(super) fn only_to_claude(app: &App) {
    let (endpoint, _, _) = app.config.connection_for(crate::store::Provider::Claude);
    assert_eq!(app.config.provider, crate::store::Provider::Claude);
    assert_eq!(endpoint, "https://api.anthropic.com/v1/messages");
    assert_eq!(app.config.endpoint, endpoint);
}

#[test]
#[ignore = "thousands of calls to a real provider"]
fn live_thousands() {
    let n = number("LIVE_N", 50);
    let cap = number("LIVE_CAP", crate::store::MAX_CONCURRENT as usize) as u32;
    let secs = number("LIVE_SECS", 540) as u64;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    crate::flow::MOST.store(cap, std::sync::atomic::Ordering::Relaxed);
    crate::runctl::ASIDE.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    // With its address: the provider alone set, the key went to the one of the default.
    app.switch_provider(crate::store::Provider::Claude);
    app.config.live_ai_auto = false;
    app.config.live_ai_web = false;
    app.config.mode = crate::store::RunMode::Parallel;
    app.config.max_concurrent = cap;
    app.config.provider_concurrent = cap;
    app.config.budget_usd = set("LIVE_USD").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let model = set("LIVE_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into());
    app.config.model = model.clone();
    if let Some(url) = set("LIVE_URL") {
        app.config.profiles.push(crate::store::ProviderProfile {
            provider: crate::store::Provider::Claude,
            endpoint: url.clone(),
            model: model.clone(),
            saved_key: "test-key".into(),
        });
        app.config.endpoint = url;
        app.config.saved_key = "test-key".into();
    } else {
        assert!(set("ANTHROPIC_API_KEY").is_some(), "no key");
        only_to_claude(&app);
    }
    let cols = crate::node::tile_columns(n, 1.6);
    let places = crate::node::tile_positions_in(n, [24.0, 24.0], cols);
    for (i, pos) in places.into_iter().enumerate() {
        let id = i + 1;
        let node = crate::node::PromptNode::new(id, format!("카드 {id}"), question(id), true, pos);
        app.nodes.push(node);
    }
    app.next_id = n + 1;
    app.zoom = 0.05;
    app.results_open = true;
    for _ in 0..3 {
        run_frame(&mut app, &mut frame, &ctx, vec![]);
    }
    let (mb, threads) = memory_mb();
    println!("LIVE n={n} cap={cap} model={model} before: {mb:.0} MB, {threads} threads");
    let t = Instant::now();
    app.run_batch();
    println!("LIVE start: {:.0} ms, status: {}", ms(t), app.status);
    if let Some(held) = app.runctl.blocked.clone() {
        println!("LIVE asked first: {:?}", held.why);
        app.run_anyway();
    }
    println!(
        "LIVE started: {:.0} ms, {} at once",
        ms(t),
        app.pending.len()
    );
    let mut frames: Vec<f64> = Vec::new();
    let mut tries: HashMap<usize, u32> = HashMap::new();
    let mut said: HashMap<String, usize> = HashMap::new();
    let (mut most, mut waiting, mut next) = (0, 0, 10);
    let mut done_before = 0;
    let mut capped = false;
    let mut ends: Vec<(f64, usize)> = Vec::new();
    while app.batch.is_active() || !app.pending.is_empty() {
        if t.elapsed().as_secs() >= secs {
            capped = true;
            app.cancel_all();
            break;
        }
        let f = Instant::now();
        run_frame(&mut app, &mut frame, &ctx, vec![]);
        frames.push(ms(f));
        most = most.max(app.pending.len());
        waiting = waiting.max(app.runctl.retry.len());
        for (id, k) in &app.runctl.attempts {
            let kept = tries.entry(*id).or_insert(0);
            *kept = (*kept).max(*k);
        }
        if app.status.contains("다시 시도합니다") {
            let words = app
                .status
                .split(": ")
                .skip(1)
                .collect::<Vec<_>>()
                .join(": ");
            let short: String = words.chars().take(110).collect();
            *said.entry(short).or_insert(0) += 1;
        }
        let done = app.batch.done_count();
        if done != done_before {
            ends.push((t.elapsed().as_secs_f64(), done));
            done_before = done;
        }
        if t.elapsed().as_secs() >= next {
            let (mb, threads) = memory_mb();
            println!(
                "LIVE {next:>4} s: done {done}, under way {}, waiting to retry {}, {mb:.0} MB, {threads} threads, frame {:.0} ms",
                app.pending.len(),
                app.runctl.retry.len(),
                frames.last().unwrap()
            );
            next += 10;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let took = t.elapsed().as_secs_f64();
    let ok = |n: &crate::node::PromptNode| {
        !n.output.is_empty() && !crate::node::is_failed_output(&n.output)
    };
    let good = app.nodes.iter().filter(|n| ok(n)).count();
    let (mb, threads) = memory_mb();
    println!(
        "LIVE end: {took:.1} s{}, ok {good}/{n}, most at once {most}, most waiting {waiting}, {mb:.0} MB, {threads} threads",
        if capped {
            " (STOPPED at the limit)"
        } else {
            ""
        }
    );
    println!(
        "LIVE frames: {}, median {:.1} ms, 95% {:.1} ms, worst {:.0} ms",
        frames.len(),
        middle(&frames, 0.5),
        middle(&frames, 0.95),
        middle(&frames, 1.0)
    );
    println!("LIVE status at the end: {}", app.status);
    let retried = tries.values().filter(|k| **k > 0).count();
    let all: u32 = tries.values().sum();
    println!(
        "LIVE retried cards {retried}, retries {all}, by most tries {:?}",
        {
            let mut by: std::collections::BTreeMap<u32, usize> = Default::default();
            for k in tries.values() {
                *by.entry(*k).or_insert(0) += 1;
            }
            by
        }
    );
    let mut said: Vec<_> = said.into_iter().collect();
    said.sort_by_key(|(_, k)| std::cmp::Reverse(*k));
    for (words, k) in said.iter().take(6) {
        println!("LIVE said {k}×: {words}");
    }
    let cost: f64 = app.nodes.iter().filter_map(|n| n.last_cost).sum();
    println!("LIVE cost by the app: ${cost:.4}");
    for part in [0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
        let want = (n as f64 * part) as usize;
        if let Some((at, _)) = ends.iter().find(|(_, k)| *k >= want) {
            println!("LIVE {:.0}% at {at:.1} s", part * 100.0);
        }
    }

    // ── What can be done with the results ──
    for (zoom, open) in [
        (1.0, true),
        (1.0, false),
        (0.3, true),
        (0.05, true),
        (0.01, true),
    ] {
        app.zoom = zoom;
        app.results_open = open;
        let mut its = Vec::new();
        for _ in 0..12 {
            let f = Instant::now();
            run_frame(&mut app, &mut frame, &ctx, vec![]);
            its.push(ms(f));
        }
        println!(
            "LIVE frame zoom {zoom} results {open}: {:.1} ms (worst {:.0})",
            middle(&its[2..], 0.5),
            middle(&its[2..], 1.0)
        );
    }
    let f = Instant::now();
    let whole = crate::node::combined_results(&app.nodes);
    println!(
        "LIVE all results: {:.0} ms, {} characters, {} KB",
        ms(f),
        whole.chars().count(),
        whole.len() / 1024
    );
    let f = Instant::now();
    let fit = crate::node::fitted_results(&app.nodes, 60_000);
    println!(
        "LIVE what an AI analysis of all results reads: {:.0} ms, {} of {} results, {} of {} characters",
        ms(f),
        fit.used,
        fit.total,
        fit.sent,
        fit.whole
    );
    for (name, made) in [("csv", 0), ("json", 1), ("md", 2)] {
        let f = Instant::now();
        let file = match made {
            2 => crate::share::to_markdown("전체 결과", &whole),
            k => crate::share::results_table(&app.nodes, k == 1, false),
        };
        println!(
            "LIVE all results as {name}: {:.0} ms, {} KB",
            ms(f),
            file.len() / 1024
        );
        if let Some(path) = set("LIVE_OUT") {
            std::fs::write(format!("{path}.{name}"), file).unwrap();
        }
    }
    let f = Instant::now();
    let saved = app.save_now();
    println!("LIVE save: {saved} {:.0} ms", ms(f));
    // The whole results as the analysis is asked, on the made-up AI: what the start costs.
    app.config.provider = crate::store::Provider::Mock;
    let f = Instant::now();
    app.start_live_ai_all(Kind::Summary);
    println!("LIVE analysis start: {:.0} ms, {}", ms(f), app.status);
    app.live_ai.start_over(true);

    if let Some(path) = set("LIVE_OUT") {
        let cards: Vec<serde_json::Value> = app
            .nodes
            .iter()
            .map(|n| {
                serde_json::json!({
                    "id": n.id, "title": n.title, "prompt": n.prompt, "output": n.output,
                    "ok": ok(n), "secs": n.last_secs, "usage": n.last_usage,
                    "cost": n.last_cost, "tries": tries.get(&n.id).copied().unwrap_or(0),
                    "by": n.answered_by,
                })
            })
            .collect();
        let all = serde_json::json!({
            "n": n, "cap": cap, "took": took, "frames": frames, "ends": ends, "cards": cards,
        });
        std::fs::write(path, all.to_string()).unwrap();
    }
}

/// The AI analysis from end to end with a real AI: a summary of long results, what is said
/// once they change, a question about the answer, a report with its review, a fact check.
#[test]
#[ignore = "calls a real provider"]
fn live_analysis() {
    use crate::liveai::{Ask, Follow, Kind, SaveAs};
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    app.switch_provider(crate::store::Provider::Claude);
    app.config.model = set("LIVE_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into());
    app.config.budget_usd = 0.5;
    app.config.live_ai_web = false;
    assert!(set("ANTHROPIC_API_KEY").is_some(), "no key");
    only_to_claude(&app);
    let sales = "| 분기 | 매출(만 원) |\n|---|---|\n| 1분기 | 1,200 |\n| 2분기 | 1,500 |\n| 3분기 | 900 |\n| 합계 | 3,700 |\n\n광고비는 120만 원에서 96만 원으로 줄었다(-20%).";
    let facts = "에펠탑은 1889년에 완공되었다. 서울 올림픽은 1986년에 열렸다. 물은 1기압에서 섭씨 100도에 끓는다.";
    let long: String = (0..4_000)
        .map(|i| format!("{i}번 손님: 커피는 좋았고 대기 시간은 {}분이었다. ", i % 17))
        .collect();
    for (title, out) in [("매출", sales), ("사실", facts), ("후기", long.as_str())] {
        app.add_node(title.into(), "p".into(), true);
        app.nodes.last_mut().unwrap().output = out.into();
    }
    let mut spent = 0.0;
    let mut wait = |app: &mut App, what: &str| {
        let t = Instant::now();
        while app.live_ai.job.is_some() {
            assert!(t.elapsed().as_secs() < 170, "{what} hung");
            std::thread::sleep(Duration::from_millis(30));
            app.poll_live_ai();
        }
        let a = app.live_ai.answers.first().expect("an answer").clone();
        let used = a.usage.unwrap_or_default();
        let usd = crate::pricing::cost(&a.model, &used, chrono::Utc::now()).unwrap_or(f64::NAN);
        spent += usd;
        println!(
            "LIVE == {what}: {:.1} s, in {} out {}, ${usd:.4} (${spent:.4} so far), sources {}, draft kept {}, error {:?}\n{}\nLIVE == end",
            t.elapsed().as_secs_f64(),
            used.input,
            used.output,
            a.sources.len(),
            a.draft.is_some(),
            a.error,
            a.copy_text(app.config.lang)
        );
        a
    };
    app.start_live_ai_all(Kind::Summary);
    let first = wait(&mut app, "summary");
    assert!(first.error.is_none());
    app.live_ai.look_again();
    app.look_for_changes(&ctx);
    println!(
        "LIVE before a change: {:?}",
        app.live_ai.changed.get(&first.id)
    );
    app.nodes[0].output = sales.replace("3,700", "3,600");
    app.live_ai.look_again();
    app.look_for_changes(&ctx);
    println!(
        "LIVE after a change: {:?}",
        app.live_ai.changed.get(&first.id)
    );
    app.ask_live_ai(Ask {
        kind: Kind::FollowUp,
        subject: first.subject.clone(),
        text: first.asked.clone(),
        follow: Some(Follow {
            earlier: first.text.clone(),
            question: "3분기에 가장 먼저 확인할 것 하나만 한 문장으로 답해 주세요.".into(),
            outside: false,
        }),
        ..Ask::default()
    });
    wait(&mut app, "follow-up");
    app.start_live_ai(Kind::Report, "매출".into(), sales.into());
    let report = wait(&mut app, "report");
    app.config.live_ai_web = true;
    app.start_live_ai(Kind::FactCheck, "사실".into(), facts.into());
    let checked = wait(&mut app, "fact check");
    let dir = std::path::PathBuf::from(set("LIVE_OUT").expect("LIVE_OUT"));
    std::fs::create_dir_all(&dir).unwrap();
    for (a, name) in [(&report, "report"), (&checked, "facts")] {
        for (as_, end) in [(SaveAs::Word, "docx"), (SaveAs::Any, "html")] {
            app.save_live_ai(a.id, as_, &dir.join(format!("{name}.{end}")));
            let t = Instant::now();
            while app.live_ai.saves() && t.elapsed().as_secs() < 60 {
                std::thread::sleep(Duration::from_millis(20));
                app.poll_live_ai();
            }
            println!("LIVE saved: {}", app.status);
        }
    }
    println!("LIVE spent ${spent:.4}");
}

/// How often a real AI vouches for a total that is wrong, and gives its reasons in another
/// language than the answer's: the same requests, many times.
#[test]
#[ignore = "calls a real provider"]
fn live_words() {
    use crate::liveai::Kind;
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    app.switch_provider(crate::store::Provider::Claude);
    app.config.model = set("LIVE_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into());
    assert!(set("ANTHROPIC_API_KEY").is_some(), "no key");
    only_to_claude(&app);
    let n = number("LIVE_N", 8);
    let sales = "| 분기 | 매출(만 원) |\n|---|---|\n| 1분기 | 1,200 |\n| 2분기 | 1,500 |\n| 3분기 | 900 |\n| 합계 | 3,700 |\n\n광고비는 120만 원에서 96만 원으로 줄었다(-20%).";
    // The same table before a long text: LIVE_LONG characters of it.
    let long: String = (0..number("LIVE_LONG", 0) / 30)
        .map(|i| format!("{i}번 손님: 커피는 좋았고 대기 시간은 {}분이었다. ", i % 17))
        .collect();
    let sales = format!("{sales}\n\n{long}");
    let facts = "에펠탑은 1889년에 완공되었다. 서울 올림픽은 1986년에 열렸다. 물은 1기압에서 섭씨 100도에 끓는다.";
    let mut spent = 0.0;
    let mut ask = |app: &mut App, kind: Kind, text: &str| {
        app.config.live_ai_web = kind == Kind::FactCheck;
        app.start_live_ai_with(kind, "결과".into(), text.into(), true);
        let t = Instant::now();
        while app.live_ai.job.is_some() {
            assert!(t.elapsed().as_secs() < 60, "hung");
            std::thread::sleep(Duration::from_millis(20));
            app.poll_live_ai();
        }
        let a = app.live_ai.answers.first().expect("an answer").clone();
        let used = a.usage.unwrap_or_default();
        spent += crate::pricing::cost(&a.model, &used, chrono::Utc::now()).unwrap_or(0.0);
        a.text
    };
    for i in 0..n {
        let text = ask(&mut app, Kind::Summary, &sales);
        for line in text
            .lines()
            .filter(|l| l.contains("합계") || l.contains("3,700"))
        {
            println!("LIVE sum {i}: {line}");
        }
    }
    let korean = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
    let (mut rows, mut other) = (0, 0);
    let facts_too = if long.is_empty() { n } else { 0 };
    for i in 0..facts_too {
        let text = ask(&mut app, Kind::FactCheck, facts);
        for line in text
            .lines()
            .filter(|l| l.starts_with("| ") && l.contains(" — "))
        {
            let why = line.split_once(" — ").unwrap().1;
            rows += 1;
            if !korean(&why.replace("시험 근거", "")) {
                other += 1;
                println!("LIVE why {i}: {why}");
            }
        }
    }
    println!("LIVE reasons {rows}, in another language {other}, spent ${spent:.4}");
}
