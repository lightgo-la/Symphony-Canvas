//! The canvas as an MCP server, so an outside agent (Claude Code and the like) can list the
//! nodes, read their outputs and run them.
//!
//! Streamable HTTP on 127.0.0.1 only, JSON answers. Every request needs the bearer token
//! shown in the settings, and a browser request from another site (an `Origin` header that
//! is not this machine) is refused, so a web page cannot drive the canvas through DNS
//! rebinding. Requests are handed to the app's frame loop over a channel; the app answers
//! from its own state, so nothing here touches nodes directly.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// Default port of the canvas server.
pub const DEFAULT_PORT: u16 = 39017;

/// Connections served at once.
const MAX_CONNECTIONS: usize = 16;
/// Longest a request may take to arrive (a slow sender is cut off). Short in tests.
const REQUEST_DEADLINE: Duration = if cfg!(test) {
    Duration::from_secs(2)
} else {
    Duration::from_secs(15)
};

/// Largest request body read (tool arguments are small).
const MAX_BODY: usize = 1 << 20;

/// A tool call for the app to answer: (tool, arguments, reply).
pub struct CanvasCall {
    pub tool: String,
    pub args: serde_json::Value,
    pub reply: mpsc::Sender<Result<String, String>>,
}

/// The running server. Dropping it stops the listener.
pub struct CanvasServer {
    pub port: u16,
    pub calls: mpsc::Receiver<CanvasCall>,
    stop: Arc<AtomicBool>,
    listener: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CanvasServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Until its thread is done the port is taken: the server a new token started right
        // after could not open it, and nothing tried again (12-22, N7). It looks at `stop`
        // every 50 ms.
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

/// A fresh random token (hex, 256 bits) from the OS-seeded hasher keys.
pub fn new_token() -> String {
    use std::hash::BuildHasher;
    let mut out = String::new();
    for i in 0..4u64 {
        let state = std::collections::hash_map::RandomState::new();
        let n = state.hash_one((i, std::time::SystemTime::now(), std::process::id()));
        out.push_str(&format!("{n:016x}"));
    }
    out
}

/// Tools the canvas offers.
fn tool_list() -> serde_json::Value {
    serde_json::json!([
        {
            "name": "canvas_list_nodes",
            "description": "List the nodes on the Symphony Canvas: id, title, mode, on/off, whether it is running or has output.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "canvas_get_output",
            "description": "Read one node's prompt, status and latest output.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "integer", "description": "Node id from canvas_list_nodes"}},
                "required": ["id"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "canvas_run_node",
            "description": "Start one node (it runs in the app; read the result later with canvas_get_output). The node's previous output is kept as its 'previous output'. With downstream: true the nodes after it run too, as a run you can follow with canvas_get_run.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "integer", "description": "Node id from canvas_list_nodes"},
                    "downstream": {"type": "boolean", "description": "Also run every node after it, in link order"}
                },
                "required": ["id"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false}
        },
        {
            "name": "canvas_run",
            "description": "Run the whole canvas (every node that is on), or one node and the nodes after it, in the app's run mode. 'vars' fills the canvas's run variables ({{var.name}} in prompts) for this run only. Returns a run_id; follow it with canvas_get_run. Refused while another run is going.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "vars": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Run variable values by name"},
                    "from": {"type": "integer", "description": "Start from this node id and run only it and the nodes after it"},
                    "wait": {"type": "integer", "description": "Seconds to wait for the end (at most 300); the answer is then the run's report. While waiting, an approval node can come back as a question for your user (input_required) if the app allows it"}
                },
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false}
        },
        {
            "name": "canvas_get_run",
            "description": "State of a run: running, waiting_approval (a person must answer in the app), done, cancelled or interrupted, with each node's status (waiting, running, retrying, done, reused, failed, branch_skipped) and output, plus what it spent.",
            "inputSchema": {
                "type": "object",
                "properties": {"run_id": {"type": "string", "description": "From canvas_run; the newest run when left out"}},
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": true}
        }
    ])
}

/// A tool `tool_list` offers (the only names a `tools/call` from outside may use).
fn listed_tool(name: &str) -> bool {
    tool_list()
        .as_array()
        .is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
}

/// A run report as it leaves this app: each approval it asks about without its one-time
/// code. The code answers the approval; handed to the caller (a model), the model could
/// approve what only a person may. Only a question to the caller's person (`input_required`)
/// carries it, in the state the client sends back.
fn without_codes(text: String) -> String {
    let Ok(mut report) = serde_json::from_str::<serde_json::Value>(&text) else {
        return text;
    };
    let Some(asks) = report.get_mut("asks").and_then(|a| a.as_array_mut()) else {
        return text;
    };
    for ask in asks {
        if let Some(map) = ask.as_object_mut() {
            map.remove("code");
        }
    }
    serde_json::to_string_pretty(&report).unwrap_or(text)
}

/// Starts listening on 127.0.0.1:`port` (0 = any free port). `wake` is called after a tool
/// call was queued, so the app runs a frame to answer it.
pub fn start(
    port: u16,
    token: String,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<CanvasServer, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("포트 {port}를 열 수 없습니다: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let worker_stop = Arc::clone(&stop);
    let wake = Arc::new(wake);
    let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let listener = std::thread::Builder::new()
        .name("canvas-mcp".to_string())
        .spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // A few clients at most; more connections are refused, not queued.
                        if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                            drop(stream);
                            continue;
                        }
                        open.fetch_add(1, Ordering::Relaxed);
                        let tx = tx.clone();
                        let token = token.clone();
                        let wake = Arc::clone(&wake);
                        let counter = Arc::clone(&open);
                        let spawned = std::thread::Builder::new()
                            .name("canvas-mcp-conn".to_string())
                            .spawn(move || {
                                serve_one(stream, &token, &tx, &*wake);
                                counter.fetch_sub(1, Ordering::Relaxed);
                            });
                        if spawned.is_err() {
                            // The closure, and its decrement, never ran.
                            open.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(CanvasServer {
        port,
        calls: rx,
        stop,
        listener: Some(listener),
    })
}

/// One HTTP request → one response.
fn serve_one(
    mut stream: TcpStream,
    token: &str,
    calls: &mpsc::Sender<CanvasCall>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let (status, body) = match read_request(&mut stream) {
        Ok((head, body)) => answer(&head, &body, token, calls, wake),
        Err(e) => (400, serde_json::json!({"error": e}).to_string()),
    };
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Bad Request",
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

fn read_request(stream: &mut TcpStream) -> Result<(String, String), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let deadline = std::time::Instant::now() + REQUEST_DEADLINE;
    // Each read may wait only for what is left of the deadline: with the socket's own
    // time-out a sender that went quiet held the connection 10 s past it.
    let read = |stream: &mut TcpStream, chunk: &mut [u8]| -> Result<usize, String> {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err("the request is too slow".to_string());
        }
        let _ = stream.set_read_timeout(Some(left));
        stream.read(chunk).map_err(|e| match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                "the request is too slow".to_string()
            }
            _ => e.to_string(),
        })
    };
    loop {
        if std::time::Instant::now() > deadline {
            return Err("the request is too slow".to_string());
        }
        let n = read(stream, &mut chunk)?;
        if n == 0 {
            return Err("the connection closed before the request ended".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(split) = find(&buf, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..split]).to_string();
            // A body sent in pieces, with no length: read as none, the call was refused as
            // not JSON (12-22, N3).
            if header(&head, "transfer-encoding")
                .is_some_and(|v| v.to_ascii_lowercase().ends_with("chunked"))
            {
                let mut sent = buf.split_off(split + 4);
                loop {
                    if let Some(body) = whole_chunks(&sent)? {
                        return Ok((head, String::from_utf8_lossy(&body).to_string()));
                    }
                    // Each piece has its size line on top of what it carries.
                    if sent.len() > 2 * MAX_BODY {
                        return Err("the request is too large".to_string());
                    }
                    let n = read(stream, &mut chunk)?;
                    if n == 0 {
                        return Err("the connection closed before the request ended".to_string());
                    }
                    sent.extend_from_slice(&chunk[..n]);
                }
            }
            let len = header(&head, "content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            if len > MAX_BODY {
                return Err("the request is too large".to_string());
            }
            while buf.len() < split + 4 + len {
                // The whole request has one deadline: a byte every few seconds held the
                // connection for good, before its token was even looked at.
                if std::time::Instant::now() > deadline {
                    return Err("the request is too slow".to_string());
                }
                let n = read(stream, &mut chunk)?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let end = (split + 4 + len).min(buf.len());
            let body = String::from_utf8_lossy(&buf[split + 4..end]).to_string();
            return Ok((head, body));
        }
        if buf.len() > 64 * 1024 {
            return Err("the header is too large".to_string());
        }
    }
}

/// The body of `sent`, a chunked one (size in hex, the bytes, a line end, … a size of 0):
/// None while more is to come.
fn whole_chunks(mut sent: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut body = Vec::new();
    loop {
        let Some(line) = find(sent, b"\r\n") else {
            return Ok(None);
        };
        let size = String::from_utf8_lossy(&sent[..line]);
        // `;name=value` after the size is an extension nobody here reads.
        let size = size.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size, 16)
            .map_err(|_| "the request body is not chunked as its header says".to_string())?;
        if size == 0 {
            return Ok(Some(body));
        }
        if size > MAX_BODY || body.len() + size > MAX_BODY {
            return Err("the request is too large".to_string());
        }
        let Some(piece) = sent.get(line + 2..line + 2 + size) else {
            return Ok(None);
        };
        body.extend_from_slice(piece);
        sent = match sent.get(line + 2 + size + 2..) {
            Some(rest) => rest,
            None => return Ok(None),
        };
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A header value (case-insensitive name).
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// An `Origin` this server accepts: none (not a browser) or this machine.
fn local_origin(origin: Option<&str>) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    let host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    // `[::1]:8080` / `[::1]`: the port follows the bracket.
    let host = if host.starts_with('[') {
        host.split_once(']')
            .map_or(host, |(h, _)| h)
            .trim_start_matches('[')
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Constant-time token comparison.
pub(crate) fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn answer(
    head: &str,
    body: &str,
    token: &str,
    calls: &mpsc::Sender<CanvasCall>,
    wake: &(dyn Fn() + Send + Sync),
) -> (u16, String) {
    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if !local_origin(header(head, "origin")) {
        return (403, r#"{"error":"origin not allowed"}"#.to_string());
    }
    let sent = header(head, "authorization")
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .unwrap_or("");
    if token.is_empty() || !same_token(sent.trim(), token) {
        return (
            401,
            r#"{"error":"missing or wrong bearer token"}"#.to_string(),
        );
    }
    if path.split('?').next() == Some("/hook") {
        if method != "POST" {
            return (405, r#"{"error":"POST only"}"#.to_string());
        }
        return hook(path, head, body, calls, wake);
    }
    if path.split('?').next() != Some("/mcp") {
        return (404, r#"{"error":"not found"}"#.to_string());
    }
    if method != "POST" {
        return (405, r#"{"error":"POST only"}"#.to_string());
    }
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(body) else {
        return (
            400,
            rpc_error(serde_json::Value::Null, -32700, "parse error"),
        );
    };
    if msg.is_array() {
        // A JSON-RPC batch got "202, nothing" and its client waited for answers.
        return (
            400,
            rpc_error(
                serde_json::Value::Null,
                -32600,
                "batch requests are not supported",
            ),
        );
    }
    let Some(id) = msg.get("id").cloned() else {
        // A notification (`notifications/initialized` and the like).
        return (202, String::new());
    };
    let method = msg["method"].as_str().unwrap_or("");
    // A stateless (2026-07-28) request states its version in `_meta`; one without is of the
    // `initialize` era, which this server keeps serving.
    let modern = crate::mcpwire::requested_version(&msg).is_some() || method == "server/discover";
    if modern && let Some(refused) = check_modern(head, &msg, method, &id) {
        return refused;
    }
    let result = match method {
        "server/discover" => serde_json::json!({
            "supportedVersions": [crate::mcpwire::MODERN],
            "capabilities": server_capabilities(),
            "_meta": {crate::mcpwire::META_SERVER: server_info()},
        }),
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
            let version = if crate::mcp::MCP_VERSIONS.contains(&asked) {
                asked
            } else {
                crate::mcp::MCP_VERSIONS[0]
            };
            serde_json::json!({
                "protocolVersion": version,
                "capabilities": server_capabilities(),
                "serverInfo": server_info(),
            })
        }
        "ping" => serde_json::json!({}),
        // Skills extension: the app answers from its approved skills.
        "skills/list" | "skills/get" | "resources/list" | "resources/read" => {
            let (reply, wait) = mpsc::channel();
            let args = msg
                .get("params")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            if calls
                .send(CanvasCall {
                    tool: method.to_string(),
                    args,
                    reply,
                })
                .is_err()
            {
                return (200, rpc_error(id, -32603, "canvas is closed"));
            }
            wake();
            match wait.recv_timeout(Duration::from_secs(15)) {
                Ok(Ok(json)) => serde_json::from_str(&json).unwrap_or_default(),
                Ok(Err(e)) => return (200, rpc_error(id, -32602, &e)),
                Err(_) => return (200, rpc_error(id, -32603, "the app did not answer in time")),
            }
        }
        "tools/list" => serde_json::json!({"tools": tool_list()}),
        "tools/call" => {
            let tool = msg["params"]["name"].as_str().unwrap_or("").to_string();
            let args = msg["params"]
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            // Only what tools/list offers: the app also answers internal routes (an
            // approval's answer, skills), and a model calling one by name approved an
            // approval that only a person may answer.
            if !listed_tool(&tool) {
                return (200, rpc_error(id, -32602, &format!("unknown tool: {tool}")));
            }
            if tool == "canvas_run" && args.get("wait").is_some() {
                run_and_wait(&msg, args, can_ask(&msg, modern), calls, wake)
            } else {
                let (reply, wait) = mpsc::channel();
                if calls.send(CanvasCall { tool, args, reply }).is_err() {
                    return (200, rpc_error(id, -32603, "canvas is closed"));
                }
                wake();
                let (text, is_error) = match wait.recv_timeout(Duration::from_secs(15)) {
                    Ok(Ok(text)) => (without_codes(text), false),
                    Ok(Err(e)) => (e, true),
                    Err(_) => ("the app did not answer in time".to_string(), true),
                };
                serde_json::json!({
                    "content": [{"type": "text", "text": text}],
                    "isError": is_error,
                })
            }
        }
        other => {
            // Stateless servers answer an unknown method with 404.
            return (
                if modern { 404 } else { 200 },
                rpc_error(id, -32601, &format!("method not found: {other}")),
            );
        }
    };
    let mut result = result;
    if modern && let Some(map) = result.as_object_mut() {
        map.entry("resultType").or_insert_with(|| "complete".into());
        // Lists and reads change with the canvas: stale at once, and per token.
        if matches!(
            method,
            "server/discover" | "tools/list" | "resources/list" | "resources/read"
        ) {
            map.insert("ttlMs".into(), 0.into());
            map.insert("cacheScope".into(), "private".into());
        }
    }
    (
        200,
        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
    )
}

fn server_capabilities() -> serde_json::Value {
    serde_json::json!({
        "tools": {},
        "resources": {},
        "extensions": {crate::mcp::SKILLS_EXTENSION: {}},
    })
}

fn server_info() -> serde_json::Value {
    serde_json::json!({"name": "symphony-canvas", "version": env!("CARGO_PKG_VERSION")})
}

/// A stateless request this server refuses (400 with the JSON-RPC error): a version it does
/// not serve, or HTTP headers that do not repeat the body (version, method, name).
fn check_modern(
    head: &str,
    msg: &serde_json::Value,
    method: &str,
    id: &serde_json::Value,
) -> Option<(u16, String)> {
    use crate::mcpwire::{HEADER_MISMATCH, MODERN, UNSUPPORTED_VERSION, header_text, name_of};
    let asked = crate::mcpwire::requested_version(msg).unwrap_or(MODERN);
    if asked != MODERN {
        let err = serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {
            "code": UNSUPPORTED_VERSION,
            "message": "Unsupported protocol version",
            "data": {"supported": [MODERN], "requested": asked},
        }});
        return Some((400, err.to_string()));
    }
    let mismatch = |what: &str, sent: Option<String>, want: &str| {
        (sent.as_deref() != Some(want)).then(|| {
            let msg = format!(
                "Header mismatch: {what} header value '{}' does not match body value '{want}'",
                sent.unwrap_or_default()
            );
            (400, rpc_error(id.clone(), HEADER_MISMATCH, &msg))
        })
    };
    let sent = |name: &str| header(head, name).and_then(header_text);
    if let Some(bad) = mismatch("MCP-Protocol-Version", sent("mcp-protocol-version"), asked) {
        return Some(bad);
    }
    if let Some(bad) = mismatch("Mcp-Method", sent("mcp-method"), method) {
        return Some(bad);
    }
    if let Some(name) = name_of(method, &msg["params"])
        && let Some(bad) = mismatch("Mcp-Name", sent("mcp-name"), &name)
    {
        return Some(bad);
    }
    None
}

/// Longest `?wait=` a webhook may ask for, in seconds.
const HOOK_WAIT_MAX: u64 = 300;

/// A query parameter of the request path.
fn query<'a>(path: &'a str, name: &str) -> Option<&'a str> {
    path.split_once('?')?
        .1
        .split('&')
        .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
}

/// Asks the app and waits for its answer.
fn ask_app(
    calls: &mpsc::Sender<CanvasCall>,
    wake: &(dyn Fn() + Send + Sync),
    tool: &str,
    args: serde_json::Value,
) -> Result<String, String> {
    let (reply, answer) = mpsc::channel();
    calls
        .send(CanvasCall {
            tool: tool.to_string(),
            args,
            reply,
        })
        .map_err(|_| "the app is closing".to_string())?;
    wake();
    answer
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| "the app did not answer".to_string())?
}

/// `POST /hook`: runs the canvas for tools that do not speak MCP (scripts, n8n, a server
/// on this PC). The JSON body's fields (or its `vars` object) become run variables, so
/// they count as values from outside like an MCP caller's. `?from=<node id>` runs from that
/// node, `?wait=<seconds>` waits for the end and answers with the run's report, and an
/// `Idempotency-Key` header starts one run per key however often the request comes.
fn hook(
    path: &str,
    head: &str,
    body: &str,
    calls: &mpsc::Sender<CanvasCall>,
    wake: &(dyn Fn() + Send + Sync),
) -> (u16, String) {
    let parsed: serde_json::Value = if body.trim().is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_str(body) {
            Ok(v) => v,
            Err(_) => return (400, r#"{"error":"the body is not JSON"}"#.to_string()),
        }
    };
    let Some(obj) = parsed.as_object() else {
        return (
            400,
            r#"{"error":"the body must be a JSON object"}"#.to_string(),
        );
    };
    let vars = match obj.get("vars") {
        Some(v) if v.is_object() => v.clone(),
        _ => parsed.clone(),
    };
    let mut args = serde_json::json!({"vars": vars});
    if let Some(from) = query(path, "from").and_then(|f| f.parse::<u64>().ok()) {
        args["from"] = from.into();
    }
    if let Some(key) = header(head, "idempotency-key")
        .map(str::trim)
        .filter(|k| !k.is_empty())
    {
        args["idempotency_key"] = key.chars().take(200).collect::<String>().into();
    }
    let started = match ask_app(calls, wake, "canvas_run", args) {
        Ok(text) => text,
        Err(e) => return (409, serde_json::json!({"error": e}).to_string()),
    };
    let wait = query(path, "wait")
        .and_then(|w| w.parse::<u64>().ok())
        .unwrap_or(0)
        .min(HOOK_WAIT_MAX);
    let Some(run_id) = serde_json::from_str::<serde_json::Value>(&started)
        .ok()
        .and_then(|v| v["run_id"].as_str().map(str::to_string))
    else {
        return (202, started);
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(wait);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(300));
        let Ok(report) = ask_app(
            calls,
            wake,
            "canvas_get_run",
            serde_json::json!({"run_id": run_id}),
        ) else {
            break;
        };
        let state = serde_json::from_str::<serde_json::Value>(&report)
            .ok()
            .and_then(|v| v["status"].as_str().map(str::to_string))
            .unwrap_or_default();
        if !matches!(state.as_str(), "running" | "waiting_approval") {
            return (200, without_codes(report));
        }
    }
    (202, started)
}

/// The caller can be asked a question (2026-07-28 elicitation in form mode, declared in
/// the request's `_meta`).
fn can_ask(msg: &serde_json::Value, modern: bool) -> bool {
    let e = &msg["params"]["_meta"][crate::mcpwire::META_CAPS]["elicitation"];
    modern && e.is_object() && (e.get("url").is_none() || e.get("form").is_some())
}

/// A text tool result.
fn tool_text(text: String, is_error: bool) -> serde_json::Value {
    serde_json::json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// `canvas_run` with `wait`: starts the run (or, sent again with the caller's answer and
/// the `requestState` it was given, passes that answer to the app and goes on with the
/// same run) and waits for its end. A plain approval node it stops at comes back as an
/// `input_required` question when the caller can be asked and the app allows it.
fn run_and_wait(
    msg: &serde_json::Value,
    mut args: serde_json::Value,
    can_ask: bool,
    calls: &mpsc::Sender<CanvasCall>,
    wake: &(dyn Fn() + Send + Sync),
) -> serde_json::Value {
    let wait = args["wait"].as_u64().unwrap_or(0).min(HOOK_WAIT_MAX);
    if let Some(map) = args.as_object_mut() {
        map.remove("wait");
    }
    let params = &msg["params"];
    let state: Option<serde_json::Value> = params["requestState"]
        .as_str()
        .and_then(|s| serde_json::from_str(s).ok());
    let run_id = match state {
        Some(state) => {
            let reply = &params["inputResponses"]["approval"];
            let decision = match reply["action"].as_str() {
                Some("accept") => reply["content"]["decision"].as_str(),
                Some("decline") => Some("reject"),
                _ => None,
            };
            // A cancelled question leaves the node waiting in the app.
            if let Some(d) = decision {
                let answer = serde_json::json!({
                    "node": state["node"],
                    "code": state["code"],
                    "approve": d == "approve",
                });
                if let Err(e) = ask_app(calls, wake, "approval/answer", answer) {
                    return tool_text(e, true);
                }
            }
            state["run"].as_str().unwrap_or_default().to_string()
        }
        None => {
            let started = match ask_app(calls, wake, "canvas_run", args) {
                Ok(text) => text,
                Err(e) => return tool_text(e, true),
            };
            match serde_json::from_str::<serde_json::Value>(&started)
                .ok()
                .and_then(|v| v["run_id"].as_str().map(str::to_string))
            {
                Some(id) => id,
                None => return tool_text(started, false),
            }
        }
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(wait);
    let mut last = serde_json::json!({"run_id": run_id, "status": "running"}).to_string();
    loop {
        if let Ok(report) = ask_app(
            calls,
            wake,
            "canvas_get_run",
            serde_json::json!({"run_id": run_id}),
        ) {
            last = report;
        }
        let report: serde_json::Value = serde_json::from_str(&last).unwrap_or_default();
        let status = report["status"].as_str().unwrap_or("");
        if !matches!(status, "running" | "waiting_approval") {
            return tool_text(without_codes(last), false);
        }
        if can_ask && let Some(ask) = report["asks"].get(0) {
            return input_required(&run_id, ask);
        }
        if std::time::Instant::now() >= deadline {
            // Still going: the caller follows it with canvas_get_run.
            return tool_text(without_codes(last), false);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The question for an approval node, and the state that brings the answer back to it.
fn input_required(run_id: &str, ask: &serde_json::Value) -> serde_json::Value {
    let title = ask["title"].as_str().unwrap_or("");
    let note = ask["note"].as_str().unwrap_or("").trim();
    let mut message = format!("Symphony Canvas: the approval node '{title}' waits for a person.");
    if !note.is_empty() {
        message.push_str(&format!("\n\n{note}"));
    }
    message.push_str(&format!(
        "\n\nWhat it would pass on:\n{}",
        ask["text"].as_str().unwrap_or("")
    ));
    let state = serde_json::json!({"run": run_id, "node": ask["node"], "code": ask["code"]});
    serde_json::json!({
        "resultType": "input_required",
        "inputRequests": {"approval": {"method": "elicitation/create", "params": {
            "mode": "form",
            "message": message,
            "requestedSchema": {
                "type": "object",
                "properties": {"decision": {
                    "type": "string",
                    "title": "Decision",
                    "enum": ["approve", "reject"],
                }},
                "required": ["decision"],
            },
        }}},
        "requestState": state.to_string(),
    })
}

fn rpc_error(id: serde_json::Value, code: i64, message: &str) -> String {
    serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_from_other_sites_are_refused() {
        assert!(local_origin(None));
        assert!(local_origin(Some("http://localhost:3000")));
        assert!(local_origin(Some("http://127.0.0.1")));
        assert!(local_origin(Some("http://[::1]")));
        assert!(local_origin(Some("http://[::1]:3000")));
        assert!(!local_origin(Some("http://[::2]")));
        assert!(!local_origin(Some("https://evil.example")));
        assert!(!local_origin(Some("http://127.0.0.1.evil.example:80")));
        assert!(!local_origin(Some("null")));
    }

    #[test]
    fn tokens_are_long_and_differ() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(same_token(&a, &a.clone()) && !same_token(&a, &b) && !same_token(&a, ""));
    }
    fn ask(head: &[(&str, &str)], body: serde_json::Value) -> (u16, serde_json::Value) {
        let mut text = "POST /mcp HTTP/1.1\r\nauthorization: Bearer T".to_string();
        for (k, v) in head {
            text.push_str(&format!("\r\n{k}: {v}"));
        }
        let (tx, _rx) = mpsc::channel();
        let (status, out) = answer(&text, &body.to_string(), "T", &tx, &|| {});
        (status, serde_json::from_str(&out).unwrap_or_default())
    }

    /// A JSON-RPC batch is refused with an answer (it got "202, nothing" and its client
    /// waited); a body that trickles in is cut off at the request's deadline.
    #[test]
    fn a_batch_is_refused_and_a_slow_body_cut_off() {
        let batch = serde_json::json!([{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}]);
        let (status, out) = ask(&[], batch);
        assert_eq!((status, out["error"]["code"].as_i64()), (400, Some(-32600)));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            let _ = s.write_all(b"POST /mcp HTTP/1.1\r\ncontent-length: 100\r\n\r\n");
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(300));
                if s.write_all(b"x").is_err() {
                    return;
                }
            }
        });
        let (mut conn, _) = listener.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let start = std::time::Instant::now();
        let got = read_request(&mut conn);
        assert!(got.is_err(), "{got:?}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        // I4: the client reads it in English, as the server's other errors (it was Korean).
        assert_eq!(got.unwrap_err(), "the request is too slow");
    }

    /// A sender that goes quiet after its headers is cut off at the request's deadline,
    /// not after the socket's longer read time-out on top.
    #[test]
    fn a_silent_sender_is_cut_off_at_the_deadline() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            let _ = s.write_all(b"POST /mcp HTTP/1.1\r\ncontent-length: 100\r\n\r\n");
            // Holds the connection open, silent, until the test ends.
            let _ = done_rx.recv_timeout(Duration::from_secs(30));
        });
        let (mut conn, _) = listener.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let start = std::time::Instant::now();
        let got = read_request(&mut conn);
        let took = start.elapsed();
        let _ = done_tx.send(());
        assert!(got.is_err(), "{got:?}");
        assert!(took < REQUEST_DEADLINE + Duration::from_secs(1), "{took:?}");
    }

    /// Only the listed tools are reachable from outside: an internal route such as the
    /// approval answer is refused, and a run's report goes out without the one-time codes.
    #[test]
    fn outside_callers_reach_only_the_listed_tools() {
        let (tx, rx) = mpsc::channel::<CanvasCall>();
        std::thread::spawn(move || {
            for call in rx {
                let reply = match call.tool.as_str() {
                    "canvas_get_run" => {
                        serde_json::json!({"run_id": "r", "status": "waiting_approval",
                        "asks": [{"node": 2, "title": "승인", "text": "t", "code": "SECRET-CODE"}]})
                        .to_string()
                    }
                    other => format!("reached {other}"),
                };
                let _ = call.reply.send(Ok(reply));
            }
        });
        let call = |name: &str| {
            let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": name, "arguments": {"node": 2, "code": "SECRET-CODE", "approve": true}}});
            let head = "POST /mcp HTTP/1.1\r\nauthorization: Bearer T";
            let (status, out) = answer(head, &body.to_string(), "T", &tx, &|| {});
            (
                status,
                serde_json::from_str::<serde_json::Value>(&out).unwrap(),
            )
        };
        for name in ["approval/answer", "skills/get", "nope"] {
            let (_, out) = call(name);
            assert!(out["error"].is_object(), "{name}: {out}");
        }
        let (_, out) = call("canvas_get_run");
        let text = out["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("SECRET-CODE"), "{text}");
        let report: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            report["asks"][0]["node"], 2,
            "the ask itself stays: {report}"
        );
    }

    fn modern(method: &str, params: serde_json::Value) -> serde_json::Value {
        serde_json::json!({"jsonrpc": "2.0", "id": 7, "method": method,
            "params": crate::mcpwire::with_meta(params)})
    }

    /// The stateless revision: discover, results marked complete and uncached, the version
    /// and headers checked against the body, 404 for an unknown method; the older era still
    /// works the old way.
    #[test]
    fn serves_stateless_requests_and_checks_their_headers() {
        let v = crate::mcpwire::MODERN;
        let ok = [
            ("MCP-Protocol-Version", v),
            ("Mcp-Method", "server/discover"),
        ];
        let (status, out) = ask(&ok, modern("server/discover", serde_json::json!({})));
        assert_eq!(status, 200, "{out}");
        assert_eq!(out["result"]["supportedVersions"], serde_json::json!([v]));
        assert_eq!(out["result"]["resultType"], "complete");
        assert_eq!(out["result"]["ttlMs"], 0);
        assert_eq!(
            out["result"]["_meta"][crate::mcpwire::META_SERVER]["name"],
            "symphony-canvas"
        );
        let (status, out) = ask(
            &[("MCP-Protocol-Version", v), ("Mcp-Method", "tools/list")],
            modern("tools/list", serde_json::json!({})),
        );
        assert_eq!(status, 200);
        assert!(
            out["result"]["tools"]
                .as_array()
                .is_some_and(|t| !t.is_empty())
        );
        assert_eq!(out["result"]["cacheScope"], "private");
        // Headers that do not repeat the body.
        let (status, out) = ask(
            &[
                ("MCP-Protocol-Version", "2025-11-25"),
                ("Mcp-Method", "tools/list"),
            ],
            modern("tools/list", serde_json::json!({})),
        );
        assert_eq!(
            (status, out["error"]["code"].as_i64()),
            (400, Some(-32020)),
            "{out}"
        );
        let (status, out) = ask(
            &[("MCP-Protocol-Version", v)],
            modern("tools/list", serde_json::json!({})),
        );
        assert_eq!(
            (status, out["error"]["code"].as_i64()),
            (400, Some(-32020)),
            "{out}"
        );
        let call = modern(
            "tools/call",
            serde_json::json!({"name": "canvas_list_nodes"}),
        );
        let (status, out) = ask(
            &[
                ("MCP-Protocol-Version", v),
                ("Mcp-Method", "tools/call"),
                ("Mcp-Name", "other"),
            ],
            call.clone(),
        );
        assert_eq!(
            (status, out["error"]["code"].as_i64()),
            (400, Some(-32020)),
            "{out}"
        );
        // A version it does not serve.
        let mut old = modern("tools/list", serde_json::json!({}));
        old["params"]["_meta"][crate::mcpwire::META_VERSION] = "1900-01-01".into();
        let (status, out) = ask(
            &[
                ("MCP-Protocol-Version", "1900-01-01"),
                ("Mcp-Method", "tools/list"),
            ],
            old,
        );
        assert_eq!(status, 400);
        assert_eq!(out["error"]["code"], -32022);
        assert_eq!(out["error"]["data"]["requested"], "1900-01-01");
        assert_eq!(out["error"]["data"]["supported"], serde_json::json!([v]));
        // Unknown method.
        let (status, _) = ask(
            &[("MCP-Protocol-Version", v), ("Mcp-Method", "nope/x")],
            modern("nope/x", serde_json::json!({})),
        );
        assert_eq!(status, 404);
        // The initialize era: as before, no stateless fields.
        let (status, out) = ask(
            &[],
            serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25"}}),
        );
        assert_eq!(status, 200);
        assert_eq!(out["result"]["protocolVersion"], "2025-11-25");
        assert!(out["result"].get("resultType").is_none());
        let (status, out) = ask(
            &[],
            serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        assert_eq!(status, 200);
        assert!(out["result"].get("ttlMs").is_none());
        let (status, _) = ask(
            &[],
            serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "nope/x"}),
        );
        assert_eq!(status, 200, "the older era keeps 200 + error");
    }

    /// 2026-12-22, N3: a body sent in chunks is read, whatever pieces it comes in. N7: once
    /// a server is dropped its port is free at once.
    #[test]
    fn a_chunked_request_is_read() {
        use std::io::{Read as _, Write as _};
        let server = start(0, "tok".into(), || {}).unwrap();
        let port = server.port;
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
        let ask = |sent: &str| {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .unwrap();
            let head = "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n";
            s.write_all(format!("{head}{sent}").as_bytes()).unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };
        let whole = ask(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        assert!(whole.starts_with("HTTP/1.1 200"), "{whole}");
        let (a, b) = body.split_at(40);
        let chunked = ask(&format!(
            "Transfer-Encoding: chunked\r\n\r\n{:x};x=1\r\n{a}\r\n{:X}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        ));
        assert!(chunked.starts_with("HTTP/1.1 200"), "{chunked}");
        assert_eq!(whole_chunks(b"4\r\nab"), Ok(None), "more is to come");
        assert!(whole_chunks(b"zz\r\nab").is_err());
        assert!(whole_chunks(format!("{:x}\r\n", MAX_BODY + 1).as_bytes()).is_err());
        for _ in 0..5 {
            drop(start(0, "t".into(), || {}).unwrap());
        }
        drop(server);
        assert!(start(port, "new".into(), || {}).is_ok(), "the port is free");
    }
}
