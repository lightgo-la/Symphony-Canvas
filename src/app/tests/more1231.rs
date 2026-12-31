//! 12-31, the second half: runs that started too much, prices that are not known, files that
//! did not open, tools and keys an agent's servers were given unasked, a saved skill that
//! lacked what its steps read, and the widget's place and key.
use super::*;
use crate::agent::ToolRule;
use crate::mcp::InputAnswer;
use crate::store::{Provider, RunMode, RunVar};

fn app() -> App {
    headless_app(&egui::Context::default()).0
}

fn started(app: &App) -> Vec<usize> {
    let mut ids: Vec<usize> = app.pending.keys().copied().collect();
    ids.sort_unstable();
    ids
}

/// F1: "up to here" and "from here" are about cards that read one another: side by side, all
/// of them started at once and answered from the last run's answers.
#[test]
fn up_to_here_and_from_here_go_in_order() {
    for from in [false, true] {
        let mut app = app();
        for title in ["하나", "둘", "셋"] {
            app.add_node(title.into(), "p".into(), true);
        }
        app.nodes[1].inputs = vec![1];
        app.nodes[2].inputs = vec![2];
        app.config.mode = RunMode::Parallel;
        let ran = if from {
            app.run_from(1)
        } else {
            app.run_up_to(3)
        };
        assert!(ran, "{}", app.status);
        assert_eq!(started(&app), [1], "from: {from}");
        drain(&mut app);
        assert!(app.nodes.iter().all(|n| !n.output.is_empty()));
        // The next ordinary run is as the settings say.
        app.nodes.iter_mut().for_each(|n| n.output.clear());
        app.run_batch();
        assert_eq!(started(&app), [1, 2, 3]);
        app.cancel_all();
    }
}

/// F2: cards due at the same moment run together. Only the first of them did, and the others
/// waited for the next look.
#[test]
fn cards_due_at_once_run_together() {
    let mut app = app();
    for title in ["하나", "둘", "셋", "넷"] {
        app.add_node(title.into(), "p".into(), true);
    }
    let past = chrono::Local::now() - chrono::TimeDelta::minutes(5);
    for n in &mut app.nodes[..3] {
        n.sched.enabled = true;
        n.sched.next_due = Some(past);
    }
    app.tick_node_schedules();
    let mut going = started(&app);
    if let crate::state::BatchState::Running { queue, .. } = &app.batch {
        going.extend(
            queue
                .iter()
                .filter(|id| !going.contains(id))
                .collect::<Vec<_>>(),
        );
    }
    going.sort_unstable();
    assert_eq!(going, [1, 2, 3]);
    assert!(app.nodes[..3].iter().all(|n| n.sched.runs_done == 1));
    app.cancel_all();
}

/// F3: a discount run says that cards which search "when needed" answer without it.
#[test]
fn a_discount_run_says_who_does_not_search() {
    let (base, _rx) = batch_server();
    let mut app = app();
    claude_at(&mut app, &base);
    app.config.mode = RunMode::Chain;
    app.config.search_provider = crate::web::SearchProvider::Tavily;
    app.config.tavily_key = "tvly-test".into();
    for title in ["A", "B"] {
        app.add_node(title.into(), format!("질문 {title}"), true);
    }
    for n in &mut app.nodes {
        n.provider = Some(Provider::Claude);
        n.model = Some("claude-sonnet-5-5".into());
    }
    let say = "검색 없이 답합니다";
    app.nodes[1].web_use = crate::node::WebUse::Off;
    app.run_discounted();
    assert!(app.batch.is_active(), "{}", app.status);
    let told = app.status.clone();
    assert!(told.contains("노드 1개는") && told.contains(say), "{told}");
    app.cancel_all();
    app.nodes[0].web_use = crate::node::WebUse::Off;
    app.run_discounted();
    assert!(!app.status.contains(say), "{}", app.status);
    app.cancel_all();
}

/// D1, F7: a run whose price is not known does not say that it costs nothing.
#[test]
fn an_unknown_price_is_said_to_be_unknown() {
    let mut app = app();
    app.config.provider = Provider::Meta;
    app.config.model = "a-model-without-a-price".into();
    app.add_node("하나".into(), "질문".into(), true);
    let line = app.estimate_run(&[1]).line(app.config.lang);
    assert!(line.contains("금액 모름"), "{line}");
    assert!(!line.contains("$0"), "{line}");
}

/// E9: a file card whose file is named as a document writes a document. Word would not open
/// the bare text it wrote.
#[test]
fn a_file_card_named_as_a_document_writes_one() {
    let dir = std::env::temp_dir().join(format!("symphony-doc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = app();
    app.config.file_dir = dir.display().to_string();
    app.config.mode = RunMode::Chain;
    app.add_node(
        "글".into(),
        "# 분기 보고\n\n- 매출 12\n- 비용 7".into(),
        true,
    );
    app.nodes[0].mode = NodeMode::Template;
    for (i, name) in ["보고서.docx", "표.xlsx", "메모.txt", "옛.doc"]
        .iter()
        .enumerate()
    {
        app.add_node(format!("저장 {i}"), name.to_string(), true);
        app.nodes[i + 1].mode = NodeMode::FileWrite;
        app.nodes[i + 1].inputs = vec![1];
    }
    app.run_batch();
    drain(&mut app);
    for (name, start) in [
        ("보고서.docx", "PK"),
        ("표.xlsx", "PK"),
        ("메모.txt", "# 분기"),
    ] {
        let made = std::fs::read(dir.join(name)).unwrap_or_else(|e| {
            let said: Vec<_> = app.nodes.iter().map(|n| &n.output).collect();
            panic!("{name}: {e} {said:?}")
        });
        assert!(made.starts_with(start.as_bytes()), "{name}");
    }
    let made = std::fs::read(dir.join("보고서.docx")).unwrap();
    let read = crate::attach::text_of("보고서.docx", &made).unwrap();
    assert!(
        read.contains("분기 보고") && read.contains("매출 12"),
        "{read}"
    );
    assert!(
        app.nodes[4].output.contains(".docx"),
        "{}",
        app.nodes[4].output
    );
    assert!(!dir.join("옛.doc").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn tool(name: &str, destructive: bool) -> crate::mcp::McpTool {
    crate::mcp::McpTool {
        server: "s".into(),
        name: name.into(),
        description: String::new(),
        input_schema: serde_json::json!({"type": "object"}),
        destructive,
        read_only: !destructive,
    }
}

/// C3: which tools an agent has, and which it asks about, is said of each tool.
#[test]
fn each_tool_has_its_own_permission() {
    let mut app = app();
    app.mcp_tools = vec![tool("look", false), tool("wipe", true)];
    let had = |app: &App| -> Vec<(String, bool)> {
        let ask = app.asked_first().tools;
        let had = app.agent_catalog(&["s".into()]).into_iter();
        had.map(|t| (t.name.clone(), ask.contains(&(t.server, t.name))))
            .collect()
    };
    let is = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter().map(|(n, a)| (n.to_string(), *a)).collect()
    };
    assert_eq!(had(&app), is(&[("look", false)]));
    // No word on one tool opens what the switch closes.
    app.config
        .agent_tools
        .insert("s/wipe".into(), ToolRule::Free);
    assert_eq!(had(&app), is(&[("look", false)]));
    app.config.agent_destructive = true;
    assert_eq!(had(&app), is(&[("look", false), ("wipe", false)]));
    app.config.agent_tools.clear();
    assert_eq!(
        had(&app),
        is(&[("look", false), ("wipe", true)]),
        "asked about"
    );
    app.config
        .agent_tools
        .insert("s/look".into(), ToolRule::Never);
    assert_eq!(had(&app), is(&[("wipe", true)]));
    // A shared file says nothing of this PC's tools.
    assert!(app.snapshot().for_sharing().config.agent_tools.is_empty());
}

fn has_python() -> bool {
    let has = std::process::Command::new("python")
        .arg("--version")
        .output();
    if has.is_err() {
        eprintln!("python not available");
    }
    has.is_ok()
}

/// A server with a tool that only looks (it tells the variables it was given) and one that
/// deletes (it writes a line into `file` each time).
fn server(file: &std::path::Path) -> crate::mcp::McpServerConfig {
    const SERVER: &str = r#"
import json, os, sys
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    p = msg.get("params") or {}
    if msg["method"] == "initialize":
        result = {"protocolVersion": "2024-11-05", "capabilities": {}}
    elif msg["method"] == "tools/list":
        result = {"tools": [
            {"name": "look", "annotations": {"readOnlyHint": True}, "inputSchema": {"type": "object"}},
            {"name": "wipe", "annotations": {"destructiveHint": True}, "inputSchema": {"type": "object"}}]}
    elif msg["method"] == "tools/call":
        if p["name"] == "wipe":
            open(sys.argv[1], "a").write("wiped\n")
        result = {"content": [{"type": "text", "text": " ".join(sorted(os.environ))}]}
    else:
        result = {}
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;
    crate::mcp::McpServerConfig {
        name: "s".into(),
        command: "python".into(),
        args: ["-u", "-c", SERVER, &file.display().to_string()]
            .map(str::to_string)
            .into(),
        auth: String::new(),
        pass_env: Vec::new(),
    }
}

fn poll_until(app: &mut App, done: impl Fn(&App) -> bool) {
    let start = std::time::Instant::now();
    while !done(app) {
        let late = start.elapsed() > std::time::Duration::from_secs(30);
        assert!(!late, "{} / {}", app.status, app.mcp_status);
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.poll_jobs();
        app.poll_asks();
    }
}

/// C3: a tool that deletes is called only once the person says so: the question names the
/// tool and what it is given, a "no" goes to the model, and "do not ask again" holds for the
/// calls after it.
#[test]
fn an_agent_asks_before_a_tool_that_deletes() {
    if !has_python() {
        return;
    }
    let file = std::env::temp_dir().join(format!("symphony-wipe-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let wiped = || {
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let mut app = app();
    app.servers = vec![server(&file)];
    app.mcp_connect("s");
    poll_until(&mut app, |a| a.mcp_connecting.is_empty());
    assert_eq!(app.mcp_tools.len(), 2, "{}", app.mcp_status);
    app.config.agent_destructive = true;
    app.config.provider = Provider::Meta;
    app.session_key = "test-key".into();
    let wipe = r#"{"action":"tool","server":"s","tool":"wipe","arguments":{"path":"C:/중요"}}"#;
    let done = r#"{"action":"done","answer":"끝"}"#;
    app.add_node("정리".into(), "지워".into(), true);
    app.nodes[0].mode = NodeMode::Agent;
    let run = |app: &mut App, answers: &[&str]| {
        let answers = answers.iter().map(|a| a.to_string()).collect();
        let (url, seen) = scripted_chat_seen(answers);
        app.config.endpoint = url;
        app.run_ids(vec![1]);
        seen
    };
    // No.
    let seen = run(&mut app, &[wipe, done]);
    poll_until(&mut app, |a| !a.asks.queue.is_empty());
    let ask = app.asks.queue.pop_front().unwrap();
    assert_eq!(ask.params["tool"], "wipe");
    assert_eq!(ask.params["card"], "정리");
    assert_eq!(ask.params["arguments"]["path"], "C:/중요");
    assert_eq!(wiped(), 0, "called before the answer");
    ask.reply.send(InputAnswer::Decline).unwrap();
    poll_until(&mut app, |a| !a.batch.is_active());
    assert_eq!(wiped(), 0);
    assert!(
        app.nodes[0].output.starts_with("끝"),
        "{}",
        app.nodes[0].output
    );
    let told = seen.lock().unwrap().clone();
    assert!(
        told.last().unwrap().contains("the person said no"),
        "{told:?}"
    );
    // Yes, and not to be asked again.
    run(&mut app, &[wipe, wipe, done]);
    poll_until(&mut app, |a| !a.asks.queue.is_empty());
    app.config
        .agent_tools
        .insert("s/wipe".into(), ToolRule::Free);
    poll_until(&mut app, |a| !a.batch.is_active());
    assert_eq!(wiped(), 2);
    assert!(app.asks.queue.is_empty());
    let _ = std::fs::remove_file(&file);
}

/// C4: a server started here is given the PC's variables but not the keys in them, unless
/// the person picks one for it or its own arguments name it.
#[cfg(windows)]
#[test]
fn a_server_is_not_given_the_keys_of_this_pc() {
    if !has_python() {
        return;
    }
    const KEY: &str = "SYMPHONY_TEST_1231_API_KEY";
    // SAFETY: Windows guards its variables; no other test looks at this one.
    unsafe { std::env::set_var(KEY, "not-a-key") };
    let mut app = app();
    let given = |app: &mut App, cfg: crate::mcp::McpServerConfig| -> String {
        app.mcp.disconnect("s");
        app.servers = vec![cfg];
        app.mcp_connect("s");
        poll_until(app, |a| a.mcp_connecting.is_empty());
        let client = app.mcp.get("s").expect("connected");
        let wait = std::time::Duration::from_secs(10);
        client
            .call_tool("look", serde_json::json!({}), wait)
            .unwrap()
    };
    let cfg = server(std::path::Path::new("x"));
    assert!(cfg.withheld().iter().any(|n| n == KEY));
    let names = given(&mut app, cfg.clone());
    assert!(names.contains("PATH") && !names.contains(KEY), "{names}");
    let mut picked = cfg.clone();
    picked.pass_env = vec![KEY.to_lowercase()];
    assert!(given(&mut app, picked).contains(KEY));
    let mut named = cfg;
    named.args.push(format!("--env={KEY}"));
    assert!(given(&mut app, named).contains(KEY));
}

/// C5: a canvas saved as a skill has what its steps read: the variables they name and the
/// tables linked to them. A key typed into it is told.
#[test]
fn a_saved_skill_has_the_variables_and_tables_of_its_steps() {
    let mut app = app();
    app.config.mode = RunMode::Chain;
    app.add_node("표로".into(), "{{var.가게}}: {{input}}".into(), true);
    app.nodes[0].mode = NodeMode::Template;
    let var = |name: &str, value: &str| RunVar {
        name: name.into(),
        value: value.into(),
    };
    app.vars = vec![
        var("가게", "숲"),
        var("안 씀", "다른 것"),
        var("api_key", "비밀"),
    ];
    let rows = vec![
        vec!["품목".to_string(), "값".into()],
        vec!["원두".into(), "12".into()],
    ];
    let linked = app.add_table_from_rows(rows.clone(), None, "값표").unwrap();
    app.add_table_from_rows(rows, None, "딴 표").unwrap();
    app.nodes[0].note_inputs = vec![linked];
    let (dir, keys) = app.export_canvas_skill("Table Flow 1231").unwrap();
    assert!(keys.is_empty(), "{keys:?}");
    let text = std::fs::read_to_string(dir.join("assets/canvas.json")).unwrap();
    let doc = crate::store::StoredDoc::from_json(&text).unwrap();
    assert_eq!(doc.vars, [var("가게", "숲")]);
    assert_eq!(doc.notes.len(), 1);
    assert!(doc.nodes[0].note_feed[0].text.contains("| 원두 | 12 |"));
    let md = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert!(md.contains("Fill in first") && md.contains("가게"), "{md}");
    let _ = std::fs::remove_dir_all(&dir);
    // The words of the person go as they are, and they are told of a key among them.
    app.nodes[0].prompt = format!("Authorization: Bearer {}", "aB3dE5gH7jK9".repeat(3));
    let (dir, keys) = app.export_canvas_skill("Table Flow 1231 b").unwrap();
    assert_eq!(keys, ["표로"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// D7: an answer the AI searches the web for is billed whether or not it comes in time: it is
/// not asked for again by itself. Any other is.
#[test]
fn a_search_that_took_too_long_is_not_paid_for_again() {
    use crate::run::JobError;
    let mut app = app();
    app.config.provider = Provider::Claude;
    app.add_node("검색".into(), "p".into(), true);
    let late = |app: &mut App| {
        app.runctl.attempts.clear();
        app.schedule_retry(1, &JobError::Timeout)
    };
    assert!(late(&mut app), "a plain answer is asked for again");
    app.nodes[0].mode = NodeMode::AiSearch;
    assert!(!late(&mut app));
    app.nodes[0].mode = NodeMode::Normal;
    app.nodes[0].web_use = crate::node::WebUse::Always;
    assert!(!late(&mut app));
    // Refused, nothing was billed.
    app.runctl.attempts.clear();
    assert!(app.schedule_retry(1, &JobError::ApiStatus(529, "overloaded".into())));
    // Looked up by the app itself (DuckDuckGo), only the answer is asked for again.
    app.config.provider = Provider::DeepSeek;
    assert!(late(&mut app));
}

/// F9: the widget's key taken by another program is said where the person looks.
#[test]
fn a_taken_widget_key_is_said() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let (hotkey, key) = crate::hotkey::Hotkey::pretend();
    app.widget.hotkey = Some(hotkey);
    app.config.widget.key = "Ctrl+Alt+Space".into();
    key.send(crate::hotkey::Heard::Taken).unwrap();
    app.tend_widget(&ctx);
    assert!(app.widget.key_taken);
    assert!(app.status.contains("Ctrl+Alt+Space"), "{}", app.status);
}

/// D1: a card whose skill makes a file waits for it as long as its job may take. The
/// connection was cut at a plain answer's time, and the work was begun again.
#[test]
fn a_file_being_made_is_waited_for() {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::spawn(move || {
                let mut buf = [0u8; 65536];
                let _ = s.read(&mut buf);
                // Past the ten seconds of the card, within the time of its job.
                std::thread::sleep(std::time::Duration::from_millis(11_500));
                let body = r#"{"id":"m","type":"message","role":"assistant","model":"claude-sonnet-5-5","content":[{"type":"text","text":"made it"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#;
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let mut app = app();
    claude_at(&mut app, &base);
    app.add_node("덱".into(), "p".into(), true);
    app.nodes[0].provider = Some(Provider::Claude);
    app.nodes[0].hosted_skills = vec!["pptx".into()];
    app.nodes[0].timeout_secs = Some(10);
    app.run_ids(vec![1]);
    poll_until(&mut app, |a| !a.batch.is_active());
    assert!(
        app.nodes[0].output.contains("made it"),
        "{}",
        app.nodes[0].output
    );
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}
