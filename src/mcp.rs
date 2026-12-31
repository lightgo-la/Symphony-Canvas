//! MCP (Model Context Protocol) client: stdio servers (a child process) and remote
//! Streamable HTTP servers (a URL).
//!
//! Supports both eras: the stateless 2026-07-28 revision (`server/discover`, then every
//! request carries its own version in `_meta`) and, when a server does not know it, the
//! `initialize` handshake of the versions before → `tools/list` → `tools/call`.
//! Stored per server: command/args or URL, and an optional bearer token (encrypted on disk,
//! stripped from exports).

use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// MCP server definition stored in the config file.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    /// Program to start, or the server URL (`https://…`) for a remote server.
    pub command: String,
    pub args: Vec<String>,
    /// Bearer token for a remote server (empty: none).
    #[serde(default, with = "crate::secret::serde_secret")]
    pub auth: String,
    /// The environment variables with keys in them that this server is given (`keys_in_env`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass_env: Vec<String>,
}

/// The environment variables of this PC that hold a key or a login, by their name or by what
/// is in them. A server started here is given one only when the person says so: each got them
/// all, the keys of every AI service with them.
pub fn keys_in_env() -> Vec<String> {
    let mut names: Vec<String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
        .filter(|(name, value)| env_is_key(name, &value.to_string_lossy()))
        .map(|(name, _)| name)
        .collect();
    names.sort();
    names
}

fn env_is_key(name: &str, value: &str) -> bool {
    // Where the network is reached through: without it a server reaches nothing.
    let proxy = name.to_ascii_lowercase().ends_with("_proxy");
    crate::store::may_be_secret(name) || (!proxy && crate::store::CREDENTIAL.is_match(value))
}

impl McpServerConfig {
    /// Whether this server gets the variable `name`: picked for it, or named in its own
    /// arguments (`docker run -e GITHUB_TOKEN …`).
    pub fn gets_env(&self, name: &str) -> bool {
        let same = |other: &str| other.eq_ignore_ascii_case(name);
        self.pass_env.iter().any(|n| same(n))
            || self.args.iter().any(|a| {
                a.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(same)
            })
    }

    /// The keys of this PC it is not given (none for a remote one, which gets no variables).
    pub fn withheld(&self) -> Vec<String> {
        if self.is_http() {
            return Vec::new();
        }
        let mut names = keys_in_env();
        names.retain(|n| !self.gets_env(n));
        names
    }

    /// A remote Streamable HTTP server rather than a program to start.
    pub fn is_http(&self) -> bool {
        let c = self.command.trim().to_ascii_lowercase();
        c.starts_with("http://") || c.starts_with("https://")
    }
}

/// Versions of the `initialize` era this client speaks, newest first. It asks for the first;
/// a server answering with another one from the list is accepted, anything else is refused.
/// The stateless revision before them is `mcpwire::MODERN`, tried first.
pub const MCP_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// How long a server gets to answer `server/discover` before it is taken for one of the
/// `initialize` era (some of those never answer a method they do not know).
const DISCOVER_WAIT: Duration = Duration::from_secs(3);

/// One MCP tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpTool {
    pub server: String,
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments (`inputSchema`); handed to providers' tool calling.
    pub input_schema: serde_json::Value,
    /// It may change or delete things: not marked read-only, and not marked
    /// `destructiveHint: false`. A missing hint counts as destructive, as MCP defines it.
    pub destructive: bool,
    /// Its server says it changes nothing (`readOnlyHint`).
    pub read_only: bool,
}

/// MCP failure reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpError {
    Spawn(String),
    Io(String),
    Timeout,
    Protocol(String),
    Server(i64, String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "서버 실행 실패: {msg}"),
            Self::Io(msg) => write!(f, "입출력 오류: {msg}"),
            Self::Timeout => write!(f, "MCP 응답 시간 초과"),
            Self::Protocol(msg) => write!(f, "프로토콜 오류: {msg}"),
            Self::Server(code, msg) => write!(f, "서버 오류({code}): {msg}"),
        }
    }
}

impl std::error::Error for McpError {}

impl McpError {
    /// The same message in the UI language (`Display` stays Korean for logs and the agent).
    pub fn display(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::t;
        match self {
            Self::Spawn(msg) => t(lang, "서버 실행 실패: {msg}").replace("{msg}", msg),
            Self::Io(msg) => t(lang, "입출력 오류: {msg}").replace("{msg}", msg),
            Self::Timeout => t(lang, "MCP 응답 시간 초과").to_string(),
            Self::Protocol(msg) => t(lang, "프로토콜 오류: {msg}").replace("{msg}", msg),
            Self::Server(code, msg) => t(lang, "서버 오류({code}): {msg}")
                .replace("{code}", &code.to_string())
                .replace("{msg}", msg),
        }
    }
}

/// Builds a single JSON-RPC request.
pub fn build_request(id: u64, method: &str, params: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    })
}

/// Extracts the tool list from a `tools/list` response.
pub fn parse_tools(server: &str, resp: &serde_json::Value) -> Result<Vec<McpTool>, McpError> {
    let result = resp
        .get("result")
        .ok_or_else(|| McpError::Protocol("result 필드 없음".to_string()))?;
    let tools = result
        .get("tools")
        .and_then(|t| t.as_array())
        .ok_or_else(|| McpError::Protocol("tools 배열 없음".to_string()))?;
    let mut out = Vec::with_capacity(tools.len());
    for t in tools {
        let name = t
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or_else(|| McpError::Protocol("tool.name 없음".to_string()))?;
        out.push(McpTool {
            server: server.to_string(),
            name: name.to_string(),
            description: t
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string(),
            input_schema: t
                .get("inputSchema")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
            // MCP's defaults: not read-only, and destructive. A tool with no hints (most
            // older servers) may delete or run things, so it is not offered as safe.
            destructive: t["annotations"]["readOnlyHint"] != true
                && t["annotations"]["destructiveHint"] != false,
            read_only: t["annotations"]["readOnlyHint"] == true,
        });
    }
    Ok(out)
}

/// "3.2 MB" of a base64 text's bytes.
fn size_of_base64(data: &str) -> String {
    let bytes = data.len() / 4 * 3;
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// One block of a tool's answer as the words a model or a card gets. What is not text is named
/// with its kind and size: a screenshot went on as three million characters of base64.
fn block_text(item: &serde_json::Value) -> String {
    let word = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let data = |v: &serde_json::Value| size_of_base64(v.as_str().unwrap_or(""));
    match item["type"].as_str().unwrap_or("") {
        "text" => word(&item["text"]),
        kind @ ("image" | "audio") => {
            format!(
                "[{kind}: {}, {}]",
                word(&item["mimeType"]),
                data(&item["data"])
            )
        }
        "resource" => {
            let r = &item["resource"];
            match r["text"].as_str() {
                Some(text) => text.to_string(),
                None => format!(
                    "[file: {} {}, {}]",
                    word(&r["uri"]),
                    word(&r["mimeType"]),
                    data(&r["blob"])
                ),
            }
        }
        "resource_link" => format!("[link: {} {}]", word(&item["name"]), word(&item["uri"])),
        _ => without_long_words(item).to_string(),
    }
}

/// `v` with its very long texts without a space (encoded data) named by their size.
fn without_long_words(v: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        J::String(s) if s.len() > 4000 && !s.contains(char::is_whitespace) => {
            J::String(format!("[data: {}]", size_of_base64(s)))
        }
        J::Array(a) => J::Array(a.iter().map(without_long_words).collect()),
        J::Object(o) => J::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), without_long_words(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Joins the text from a `tools/call` response. Returns Err when `isError` is set.
pub fn parse_tool_result(resp: &serde_json::Value) -> Result<String, McpError> {
    let result = resp
        .get("result")
        .ok_or_else(|| McpError::Protocol("result 필드 없음".to_string()))?;
    let mut text = String::new();
    if let Some(contents) = result.get("content").and_then(|c| c.as_array()) {
        for item in contents {
            let s = block_text(item);
            if !s.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&s);
            }
        }
    }
    if text.is_empty() {
        // Without blocks, the answer's own JSON.
        text = without_long_words(result).to_string();
    }
    if result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return Err(McpError::Server(-1, text));
    }
    Ok(text)
}

fn check_rpc_error(resp: &serde_json::Value) -> Result<(), McpError> {
    // `"error": null` next to a result is how some servers say there was none.
    if let Some(err) = resp.get("error").filter(|e| !e.is_null()) {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown")
            .to_string();
        return Err(McpError::Server(code, msg));
    }
    Ok(())
}

/// Splits a server argument line on whitespace, keeping "double-quoted" parts together
/// (e.g. a script path under "...\My MCP Servers\...").
pub fn split_args(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

/// Messages a stdio server's reader keeps for the next call (more are dropped).
const INBOX_MAX: usize = 1024;
/// Longest line read from a stdio server; a longer one is skipped.
const LINE_MAX: usize = 16 * 1024 * 1024;
/// The most of one answer read from a remote server.
const BODY_MAX: usize = 64 * 1024 * 1024;
/// A remote server's answer longer than that.
fn too_long() -> McpError {
    McpError::Protocol("서버 응답이 너무 큽니다".to_string())
}
/// How long a tool call waits for its turn at a server that takes one at a time.
const TURN_WAIT: Duration = Duration::from_secs(3600);

/// One line of at most `max` bytes. `Ok(None)`: a longer line, skipped to its end.
/// `Err` at the end of the stream.
fn read_capped_line(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<Option<String>> {
    use std::io::Read as _;
    buf.clear();
    let n = reader
        .by_ref()
        .take(max as u64 + 1)
        .read_until(b'\n', buf)?;
    if n == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    if buf.ends_with(b"\n") || buf.len() <= max {
        return Ok(Some(String::from_utf8_lossy(buf).into_owned()));
    }
    // Too long: read away the rest of it.
    loop {
        buf.clear();
        let n = reader.by_ref().take(64 * 1024).read_until(b'\n', buf)?;
        if n == 0 || buf.ends_with(b"\n") {
            return Ok(None);
        }
    }
}

/// Lines waiting for the writer at most; a server that stops reading fills this, then
/// sends fail at once instead of piling up.
const WRITES_MAX: usize = 64;

/// The server's stdin, written on a thread of its own. A server that stopped reading
/// filled the pipe and a write blocked for good, the caller (and the call lock with it)
/// waiting past every time limit; now a call waits for its write only until its deadline.
struct StdinWriter {
    tx: mpsc::SyncSender<(String, mpsc::SyncSender<std::io::Result<()>>)>,
}

impl StdinWriter {
    fn spawn(mut stdin: ChildStdin) -> Self {
        let (tx, rx) =
            mpsc::sync_channel::<(String, mpsc::SyncSender<std::io::Result<()>>)>(WRITES_MAX);
        std::thread::Builder::new()
            .name("mcp-stdin".to_string())
            .spawn(move || {
                // Ends when the client is dropped (the sender goes) or the pipe breaks.
                for (line, done) in rx {
                    let wrote = writeln!(stdin, "{line}").and_then(|()| stdin.flush());
                    let broken = wrote.is_err();
                    let _ = done.try_send(wrote);
                    if broken {
                        break;
                    }
                }
            })
            .ok();
        Self { tx }
    }

    /// Writes `line`, waiting for it until `wait` has passed.
    fn send(&self, line: String, wait: Duration) -> Result<(), McpError> {
        let (done, written) = mpsc::sync_channel(1);
        match self.tx.try_send((line, done)) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => return Err(McpError::Timeout),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                return Err(McpError::Io("서버 입력 종료".to_string()));
            }
        }
        match written.recv_timeout(wait) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(McpError::Io(e.to_string())),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(McpError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(McpError::Io("서버 입력 종료".to_string()))
            }
        }
    }

    /// Writes `line` when it can, waiting for nothing (answers and notes on the side).
    fn post(&self, line: String) {
        let (done, _) = mpsc::sync_channel(1);
        let _ = self.tx.try_send((line, done));
    }
}

/// A server's own request answered: ping with the empty result, anything else "not
/// supported" (a notification, with no id, needs nothing).
fn answer_server_request(stdin: &StdinWriter, body: &serde_json::Value) {
    let Some(rid) = body.get("id") else {
        return;
    };
    let reply = if body["method"].as_str() == Some("ping") {
        serde_json::json!({"jsonrpc": "2.0", "id": rid, "result": {}})
    } else {
        serde_json::json!({"jsonrpc": "2.0", "id": rid,
            "error": {"code": -32601, "message": "not supported by this client"}})
    };
    stdin.post(reply.to_string());
}

struct Incoming {
    id: Option<u64>,
    body: serde_json::Value,
}

/// How requests reach the server.
enum Transport {
    /// A child process speaking newline-delimited JSON-RPC on stdin/stdout.
    Stdio {
        child: Child,
        stdin: StdinWriter,
        inbox: Mutex<mpsc::Receiver<Incoming>>,
        /// Raised by the reader when the server's output ended: it died (or closed it),
        /// and nothing it was asked will be answered.
        ended: Arc<std::sync::atomic::AtomicBool>,
        /// `npx` runs the server as a grandchild (cmd.exe → node); killing `child` alone
        /// left it running. Dropped after `drop` kills the child, taking the tree with it.
        _tree: Option<crate::proctree::ProcessTree>,
    },
    /// Streamable HTTP: each message is a POST; the answer is JSON or an event stream.
    Http {
        url: String,
        auth: String,
        /// `Mcp-Session-Id` the server handed out at initialize, sent back on every request.
        session: Mutex<Option<String>>,
    },
}

/// What a request whose session the server ended fails with (after one new session).
const SESSION_GONE: &str = "서버 세션이 끝났습니다. 다시 연결하세요";

/// `initialize`'s parameters.
fn init_params() -> serde_json::Value {
    serde_json::json!({
        "protocolVersion": MCP_VERSIONS[0],
        "capabilities": {},
        "clientInfo": {"name": "symphony-canvas", "version": env!("CARGO_PKG_VERSION")},
    })
}

/// One live MCP server connection.
pub struct McpClient {
    server_name: String,
    /// Its URL or command line: a name can be reused for another server.
    place: String,
    transport: Transport,
    /// Sends only one request at a time (a program; a remote server takes several calls).
    call_lock: Mutex<()>,
    /// One new session at a time (see `start_session_again`).
    session_lock: Mutex<()>,
    next_id: AtomicU64,
    /// Protocol version agreed at initialize, or the stateless one.
    protocol: Mutex<String>,
    /// Speaks the stateless revision: no handshake, `_meta` on every request.
    modern: AtomicBool,
    /// Argument schemas from the last `tools/list`, for the `Mcp-Param-…` headers.
    schemas: Mutex<HashMap<String, serde_json::Value>>,
    /// Server capabilities from initialize.
    capabilities: Mutex<serde_json::Value>,
    /// `skills/list` entries, read at connect when the server offers the Skills extension.
    skills: Mutex<Vec<serde_json::Value>>,
    /// Where a server's questions to the person go (the app's window). None: nobody can
    /// answer, so a call that needs input fails.
    asker: Mutex<Option<std::sync::mpsc::Sender<InputAsk>>>,
}

/// A person's answer to a server's question (MCP elicitation).
#[derive(Clone, Debug, PartialEq)]
pub enum InputAnswer {
    /// Form mode: the values; URL mode: Null (the person agreed to go to the page).
    Accept(serde_json::Value),
    Decline,
    Cancel,
}

impl InputAnswer {
    fn to_json(&self) -> serde_json::Value {
        match self {
            InputAnswer::Accept(v) if !v.is_null() => {
                serde_json::json!({"action": "accept", "content": v})
            }
            InputAnswer::Accept(_) => serde_json::json!({"action": "accept"}),
            InputAnswer::Decline => serde_json::json!({"action": "decline"}),
            InputAnswer::Cancel => serde_json::json!({"action": "cancel"}),
        }
    }
}

/// A server asks the person something in the middle of a call (`elicitation/create`
/// params: `mode`, `message`, `requestedSchema` or `url`).
pub struct InputAsk {
    pub server: String,
    pub params: serde_json::Value,
    pub reply: std::sync::mpsc::Sender<InputAnswer>,
    /// Alive while the call waits for the answer.
    pub waiting: std::sync::Weak<()>,
}

/// Puts one question of `server` (or about one of its tools) in front of the person and waits
/// for the answer, as long as `going` says that somebody wants it.
pub(crate) fn ask_person(
    tx: &std::sync::mpsc::Sender<InputAsk>,
    server: &str,
    params: &serde_json::Value,
    going: &dyn Fn() -> bool,
) -> Result<InputAnswer, McpError> {
    let (reply, answer) = std::sync::mpsc::channel();
    let waiting = std::sync::Arc::new(());
    tx.send(InputAsk {
        server: server.to_string(),
        params: params.clone(),
        reply,
        waiting: std::sync::Arc::downgrade(&waiting),
    })
    .map_err(|_| McpError::Protocol("앱이 질문을 받지 못했습니다".to_string()))?;
    let until = Instant::now() + ASK_WAIT;
    loop {
        let got = answer.recv_timeout(LOOK);
        if !going() {
            return Err(McpError::Protocol("취소됨".to_string()));
        }
        match got {
            Ok(answer) => return Ok(answer),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < until => {}
            Err(_) => return Err(McpError::Timeout),
        }
    }
}

/// Times one request may be sent again with the person's answers.
const INPUT_ROUNDS: usize = 8;
/// How long a question waits for the person.
const ASK_WAIT: Duration = Duration::from_secs(15 * 60);
/// Task polling interval bounds (ms).
const POLL_MIN_MS: u64 = 500;
/// How often a wait looks whether anybody still wants its answer.
const LOOK: Duration = Duration::from_millis(250);
const POLL_MAX_MS: u64 = 60_000;

/// The MCP Skills extension id (SEP-2640).
pub const SKILLS_EXTENSION: &str = "io.modelcontextprotocol/skills";

impl Drop for McpClient {
    fn drop(&mut self) {
        // Kill the child process on disconnect/replace so it never stays a zombie.
        // Closing stdout also lets the receiver thread exit.
        if let Transport::Stdio { child, .. } = &mut self.transport {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl McpClient {
    /// Starts the server (or reaches the URL) and completes the handshake.
    pub fn connect(config: &McpServerConfig, timeout: Duration) -> Result<Self, McpError> {
        let transport = if config.is_http() {
            Transport::Http {
                url: config.command.trim().to_string(),
                auth: config.auth.trim().to_string(),
                session: Mutex::new(None),
            }
        } else {
            Self::spawn_stdio(config)?
        };
        let client = Self {
            server_name: config.name.clone(),
            place: place_of(config),
            transport,
            call_lock: Mutex::new(()),
            session_lock: Mutex::new(()),
            next_id: AtomicU64::new(1),
            protocol: Mutex::new(MCP_VERSIONS[0].to_string()),
            modern: AtomicBool::new(false),
            schemas: Mutex::new(HashMap::new()),
            capabilities: Mutex::new(serde_json::Value::Null),
            skills: Mutex::new(Vec::new()),
            asker: Mutex::new(None),
        };
        if !client.discover(timeout.min(DISCOVER_WAIT))?
            && let Err(first) = client.initialize(timeout)
        {
            // A stateless server that was slow to start (npx -y, uvx) missed the short
            // discover wait and has no initialize: ask it again, with the full time.
            if !client.discover(timeout)? {
                return Err(first);
            }
        }
        Ok(client)
    }

    /// Whether the server speaks the stateless revision.
    pub fn is_modern(&self) -> bool {
        self.modern.load(Ordering::Relaxed)
    }

    /// `server/discover`: Ok(true) for a stateless server (ready, no handshake), Ok(false)
    /// for one of the `initialize` era, Err for a stateless server none of whose versions
    /// this client speaks. Any error other than "unsupported version", or no answer, means
    /// the older era: those servers answer -32601, -32602 or nothing.
    fn discover(&self, wait: Duration) -> Result<bool, McpError> {
        use crate::mcpwire::{MODERN, UNSUPPORTED_VERSION};
        self.modern.store(true, Ordering::Relaxed);
        let resp = self.call_raw("server/discover", serde_json::json!({}), wait);
        self.modern.store(false, Ordering::Relaxed);
        let Ok(resp) = resp else {
            return Ok(false);
        };
        let listed = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let supported = match (resp.get("result"), resp.get("error")) {
            (Some(result), _) => listed(&result["supportedVersions"]),
            (None, Some(err)) if err["code"].as_i64() == Some(UNSUPPORTED_VERSION) => {
                listed(&err["data"]["supported"])
            }
            _ => return Ok(false),
        };
        // An answer without versions is no discover result.
        if supported.is_empty() {
            return Ok(false);
        }
        if supported.iter().any(|v| v == MODERN) && resp.get("result").is_some() {
            let result = &resp["result"];
            if let Ok(mut p) = self.protocol.lock() {
                *p = MODERN.to_string();
            }
            if let Ok(mut c) = self.capabilities.lock() {
                *c = result.get("capabilities").cloned().unwrap_or_default();
            }
            self.modern.store(true, Ordering::Relaxed);
            return Ok(true);
        }
        // Serves an older version too: that one goes through `initialize`.
        if supported.iter().any(|v| MCP_VERSIONS.contains(&v.as_str())) {
            return Ok(false);
        }
        Err(McpError::Protocol(format!(
            "서버의 MCP 버전 {}을(를) 지원하지 않습니다 (지원: {MODERN}, {})",
            supported.join(", "),
            MCP_VERSIONS.join(", ")
        )))
    }

    fn spawn_stdio(config: &McpServerConfig) -> Result<Transport, McpError> {
        let withheld = config.withheld();
        let spawn = |program: &str| {
            let mut cmd = Command::new(program);
            cmd.args(&config.args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            for name in &withheld {
                cmd.env_remove(name);
            }
            // CREATE_NO_WINDOW: the release build has no console, so each server would
            // otherwise open its own console window (and closing it kills the server).
            #[cfg(windows)]
            let flags = crate::proctree::NO_WINDOW;
            #[cfg(not(windows))]
            let flags = 0;
            crate::proctree::spawn_in_tree(&mut cmd, flags)
        };
        let (mut child, tree) = match spawn(&config.command) {
            Ok(started) => started,
            // `npx`, `uvx` etc. are `.cmd` shims on Windows, which Command doesn't resolve by itself.
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::NotFound
                    && std::path::Path::new(&config.command).extension().is_none() =>
            {
                spawn(&format!("{}.cmd", config.command))
                    .map_err(|_| McpError::Spawn(format!("{}: {e}", config.command)))?
            }
            Err(e) => return Err(McpError::Spawn(format!("{}: {e}", config.command))),
        };
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Spawn("stdin 파이프 실패".to_string()))?;
        let stdout: ChildStdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Spawn("stdout 파이프 실패".to_string()))?;

        // Bounded, and lines capped: a chatty server's logs and progress notes piled up for
        // as long as it was connected, and one endless line grew without limit.
        let (tx, rx) = mpsc::sync_channel(INBOX_MAX);
        let reader_name = format!("mcp-{}", config.name);
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader_ended = Arc::clone(&ended);
        std::thread::Builder::new()
            .name(reader_name)
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    let line = match read_capped_line(&mut reader, &mut buf, LINE_MAX) {
                        Ok(Some(line)) => line,
                        Ok(None) => continue,
                        Err(_) => {
                            // End of output: the server is gone.
                            reader_ended.store(true, Ordering::SeqCst);
                            break;
                        }
                    };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Ok(body) = serde_json::from_str::<serde_json::Value>(line) {
                        let id = body.get("id").and_then(|v| v.as_u64());
                        match tx.try_send(Incoming { id, body }) {
                            Ok(()) | Err(mpsc::TrySendError::Full(_)) => {}
                            Err(mpsc::TrySendError::Disconnected(_)) => break,
                        }
                    }
                }
            })
            .map_err(|e| McpError::Spawn(format!("수신 스레드 실패: {e}")))?;
        Ok(Transport::Stdio {
            child,
            stdin: StdinWriter::spawn(stdin),
            inbox: Mutex::new(rx),
            ended,
            _tree: tree,
        })
    }

    /// Protocol version agreed with the server.
    pub fn protocol_version(&self) -> String {
        self.protocol.lock().map(|p| p.clone()).unwrap_or_default()
    }

    fn initialize(&self, timeout: Duration) -> Result<(), McpError> {
        let resp = self.call("initialize", init_params(), timeout)?;
        self.take_init(&resp)?;
        self.notify("notifications/initialized", timeout)
    }

    /// A Streamable HTTP server lost the session (404 to a request that had its id): a new
    /// one, as the spec asks — initialize without the old id, then `initialized`. Sent
    /// directly, under the call lock its caller holds.
    fn start_session_again(&self, timeout: Duration) -> Result<(), McpError> {
        let _one = self.session_lock.lock().unwrap_or_else(|e| e.into_inner());
        // Another call lost the same session and has a new one already.
        if let Transport::Http { session, .. } = &self.transport
            && session.lock().is_ok_and(|s| s.is_some())
        {
            return Ok(());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let resp = self
            .http_post(
                &build_request(id, "initialize", init_params()),
                true,
                timeout,
            )?
            .ok_or_else(|| McpError::Protocol("응답 없음".to_string()))?;
        check_rpc_error(&resp)?;
        self.take_init(&resp)?;
        let note = serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.http_post(&note, false, timeout).map(|_| ())
    }

    /// Keeps what an `initialize` answer agreed: the version and the capabilities.
    fn take_init(&self, resp: &serde_json::Value) -> Result<(), McpError> {
        let Some(result) = resp.get("result") else {
            return Err(McpError::Protocol("initialize 실패".to_string()));
        };
        let agreed = result
            .get("protocolVersion")
            .and_then(|v| v.as_str())
            .unwrap_or(MCP_VERSIONS[0]);
        if !MCP_VERSIONS.contains(&agreed) {
            return Err(McpError::Protocol(format!(
                "서버의 MCP 버전 {agreed}을(를) 지원하지 않습니다 (지원: {})",
                MCP_VERSIONS.join(", ")
            )));
        }
        if let Ok(mut p) = self.protocol.lock() {
            *p = agreed.to_string();
        }
        if let Ok(mut c) = self.capabilities.lock() {
            *c = result.get("capabilities").cloned().unwrap_or_default();
        }
        Ok(())
    }

    /// Sends a notification (no response).
    fn notify(&self, method: &str, timeout: Duration) -> Result<(), McpError> {
        let note = serde_json::json!({"jsonrpc": "2.0", "method": method});
        match &self.transport {
            Transport::Stdio { stdin, .. } => stdin.send(note.to_string(), timeout),
            Transport::Http { .. } => self.http_post(&note, false, timeout).map(|_| ()),
        }
    }

    /// One POST to a Streamable HTTP server. With `expect` the response to `body`'s id is
    /// read from the JSON or event-stream answer.
    fn http_post(
        &self,
        body: &serde_json::Value,
        expect: bool,
        timeout: Duration,
    ) -> Result<Option<serde_json::Value>, McpError> {
        let Transport::Http { url, auth, session } = &self.transport else {
            return Err(McpError::Protocol("HTTP 전송이 아닙니다".to_string()));
        };
        let http = crate::http::api_client(timeout).map_err(McpError::Io)?;
        let mut req = http
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .body(body.to_string());
        if !auth.is_empty() {
            req = req.bearer_auth(auth);
        }
        let method = body.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let mut sent_session = None;
        if self.is_modern() {
            // Stateless: the version, method and name ride along as headers too (the
            // server checks they match the body), and so do arguments the tool marks.
            req = req
                .header("MCP-Protocol-Version", crate::mcpwire::MODERN)
                .header("Mcp-Method", method);
            if let Some(name) = crate::mcpwire::name_of(method, &body["params"]) {
                req = req.header("Mcp-Name", crate::mcpwire::header_value(&name));
            }
            if method == "tools/call" {
                let tool = body["params"]["name"].as_str().unwrap_or("");
                let schema = self
                    .schemas
                    .lock()
                    .ok()
                    .and_then(|s| s.get(tool).cloned())
                    .unwrap_or_default();
                let headers = crate::mcpwire::param_headers(&schema, &body["params"]["arguments"])
                    .map_err(|e| McpError::Protocol(format!("{tool}: {e}")))?;
                for (name, value) in headers {
                    req = req.header(name, value);
                }
            }
        } else {
            if let Some(sid) = session.lock().ok().and_then(|s| s.clone()) {
                sent_session = Some(sid.clone());
                req = req.header("Mcp-Session-Id", sid);
            }
            if method != "initialize" {
                req = req.header("MCP-Protocol-Version", self.protocol_version());
            }
        }
        let resp = req.send().map_err(|e| {
            if e.is_timeout() {
                McpError::Timeout
            } else {
                // Not `e.to_string()`: it names the URL, and a hosted server's key often
                // rides in its query. It went to the agent, the model and the records.
                McpError::Io(crate::http::why(&e))
            }
        })?;
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|_| !self.is_modern())
            && let Ok(mut s) = session.lock()
        {
            *s = Some(sid.to_string());
        }
        let status = resp.status();
        if !status.is_success() {
            use std::io::Read as _;
            let mut raw = Vec::new();
            let _ = resp.take(1024 * 1024).read_to_end(&mut raw);
            let text = String::from_utf8_lossy(&raw).into_owned();
            // A stateless server answers a refused request (wrong version, a header that
            // does not match) with 400 and the JSON-RPC error in the body.
            if expect
                && self.is_modern()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                && v.get("error").is_some_and(|e| e["code"].is_i64())
            {
                return Ok(Some(v));
            }
            let text: String = text.chars().take(300).collect();
            if status.as_u16() == 404 && sent_session.is_some() {
                // The session is gone: its id must not go on the new one's initialize. One
                // that another call has started meanwhile stays.
                if let Ok(mut s) = session.lock()
                    && *s == sent_session
                {
                    *s = None;
                }
                return Err(McpError::Protocol(SESSION_GONE.to_string()));
            }
            return Err(McpError::Server(i64::from(status.as_u16()), text));
        }
        if !expect {
            return Ok(None);
        }
        let want = body.get("id").cloned();
        let is_stream = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        if !is_stream {
            use std::io::Read as _;
            let mut raw = Vec::new();
            resp.take(BODY_MAX as u64 + 1)
                .read_to_end(&mut raw)
                .map_err(|e| McpError::Io(crate::http::why_read(&e)))?;
            if raw.len() > BODY_MAX {
                return Err(too_long());
            }
            let v: serde_json::Value = serde_json::from_slice(&raw)
                .map_err(|e| McpError::Protocol(format!("응답 JSON 오류: {e}")))?;
            return Ok(Some(v));
        }
        // The stream may carry server requests and notifications before our response.
        let mut reader = BufReader::new(resp);
        let mut data = String::new();
        let mut buf = Vec::new();
        let mut ended = false;
        // The whole answer within the limit: reqwest's limit covers each read alone, so a
        // server sending progress every few seconds held the call (and the server's lock)
        // for ever. On the limit the server is told to stop, as over stdio.
        let deadline = Instant::now() + timeout;
        // A server may close right after its answer, without the empty line that ends an
        // event: one more is read after the last (12-22, N10).
        while !ended {
            if Instant::now() >= deadline {
                if let Some(id) = want.as_ref() {
                    let note = serde_json::json!({"jsonrpc": "2.0",
                        "method": "notifications/cancelled",
                        "params": {"requestId": id, "reason": "timeout"}});
                    let _ = self.http_post(&note, false, Duration::from_secs(5));
                }
                return Err(McpError::Timeout);
            }
            let line = match read_capped_line(&mut reader, &mut buf, LINE_MAX) {
                Ok(Some(line)) => line,
                Ok(None) => return Err(too_long()),
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    ended = true;
                    String::new()
                }
                Err(e) => return Err(McpError::Io(crate::http::why_read(&e))),
            };
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(rest) = line.strip_prefix("data:") {
                if data.len() + rest.len() > BODY_MAX {
                    return Err(too_long());
                }
                data.push_str(rest.trim_start());
                continue;
            }
            if line.is_empty() && !data.is_empty() {
                let event = std::mem::take(&mut data);
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&event) {
                    if v.get("method").is_none() && v.get("id") == want.as_ref() {
                        return Ok(Some(v));
                    }
                    // A request from the server (it waits for an answer): ping gets the empty
                    // result, anything else "not supported" instead of silence.
                    if let (Some(method), Some(rid)) = (v["method"].as_str(), v.get("id")) {
                        let reply = if method == "ping" {
                            serde_json::json!({"jsonrpc": "2.0", "id": rid, "result": {}})
                        } else {
                            serde_json::json!({"jsonrpc": "2.0", "id": rid,
                                "error": {"code": -32601, "message": "not supported by this client"}})
                        };
                        let _ = self.http_post(&reply, false, timeout);
                    }
                }
            }
        }
        Err(McpError::Io(
            "서버 스트림이 응답 없이 끝났습니다".to_string(),
        ))
    }

    /// Where this client's servers ask the person (see `InputAsk`).
    pub fn set_asker(&self, tx: std::sync::mpsc::Sender<InputAsk>) {
        if let Ok(mut a) = self.asker.lock() {
            *a = Some(tx);
        }
    }

    /// A request and its answer, error objects included. A stateless server gets the
    /// version and identity in `_meta`. "Input required" asks the person and sends the
    /// request again (new id) with the answers and the server's `requestState` as it was;
    /// a task is followed with `tasks/get` until it ends.
    fn call(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, McpError> {
        self.call_while(method, params, timeout, &|| true)
    }

    /// The same, given up (and cancelled on the server) once `going` says that nobody wants
    /// the answer.
    fn call_while(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value, McpError> {
        let mut params = params;
        for _ in 0..INPUT_ROUNDS {
            let resp = self.call_raw_while(method, params.clone(), timeout, going)?;
            check_rpc_error(&resp)?;
            match resp["result"]["resultType"].as_str() {
                Some("input_required") => {
                    let result = &resp["result"];
                    let answers = self.gather(&result["inputRequests"], going)?;
                    if let Some(map) = params.as_object_mut() {
                        map.remove("inputResponses");
                        map.remove("requestState");
                        if !answers.is_empty() {
                            map.insert("inputResponses".into(), serde_json::Value::Object(answers));
                        }
                        // Echoed exactly, never read: it is the server's.
                        if let Some(state) = result.get("requestState") {
                            map.insert("requestState".into(), state.clone());
                        }
                    }
                }
                Some("task") if method == "tools/call" => {
                    return self.follow_task(&resp, timeout, going);
                }
                _ => return Ok(resp),
            }
        }
        Err(McpError::Protocol(format!(
            "서버가 입력을 {INPUT_ROUNDS}번 넘게 요구했습니다(input_required)"
        )))
    }

    /// The person's answers to a server's `inputRequests`, keyed like them.
    fn gather(
        &self,
        requests: &serde_json::Value,
        going: &dyn Fn() -> bool,
    ) -> Result<serde_json::Map<String, serde_json::Value>, McpError> {
        let mut out = serde_json::Map::new();
        let Some(map) = requests.as_object() else {
            return Ok(out);
        };
        for (key, req) in map {
            if req["method"] != "elicitation/create" {
                // Sampling and roots were never offered by this client.
                return Err(McpError::Protocol(format!(
                    "서버가 이 앱이 하지 않는 요청을 했습니다: {}",
                    req["method"].as_str().unwrap_or("?")
                )));
            }
            let answer = self.ask(&req["params"], going)?;
            out.insert(key.clone(), answer.to_json());
        }
        Ok(out)
    }

    /// Puts one question in front of the person and waits for the answer. Given up with the
    /// run: answered after a cancel, it set the tool going (12-27, D9).
    fn ask(
        &self,
        params: &serde_json::Value,
        going: &dyn Fn() -> bool,
    ) -> Result<InputAnswer, McpError> {
        let tx = self
            .asker
            .lock()
            .ok()
            .and_then(|a| a.clone())
            .ok_or_else(|| {
                McpError::Protocol(
                    "서버가 사람의 입력을 요구하지만(input_required) 물어볼 창이 없는 실행입니다"
                        .to_string(),
                )
            })?;
        ask_person(&tx, &self.server_name, params, going)
    }

    /// Follows a task a tool call turned into: polls `tasks/get` at the server's pace,
    /// answers its questions with `tasks/update` (each key once), and returns the tool's
    /// result. Past the time limit the task is cancelled.
    fn follow_task(
        &self,
        created: &serde_json::Value,
        timeout: Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value, McpError> {
        let task = &created["result"];
        let id = task["taskId"]
            .as_str()
            .ok_or_else(|| McpError::Protocol("작업 id가 없습니다".to_string()))?
            .to_string();
        // On disk while followed: an app closed meanwhile cancels it on the next connect.
        let _logged = tasklog::Following::start(&self.server_name, &self.place, &id);
        let mut over = false;
        let got = self.task_result(task, &id, timeout, &mut over, going);
        // However it is given up (time, a question nobody could answer, a server that sent
        // nonsense, a node that was cancelled), a task still going goes on doing what it does
        // (12-23, n4).
        if got.is_err() && !over {
            let _ = self.call_raw(
                "tasks/cancel",
                serde_json::json!({"taskId": id}),
                Duration::from_secs(5),
            );
        }
        got
    }

    /// `follow_task`'s loop. `over`: the server said that the task has ended.
    fn task_result(
        &self,
        task: &serde_json::Value,
        id: &str,
        timeout: Duration,
        over: &mut bool,
        going: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value, McpError> {
        let mut deadline = Instant::now() + timeout;
        let mut answered: std::collections::HashSet<String> = Default::default();
        let mut state = task.clone();
        loop {
            match state["status"].as_str().unwrap_or("") {
                "completed" if state.get("result").is_some() => {
                    return Ok(serde_json::json!({"result": state["result"].clone()}));
                }
                "failed" => {
                    *over = true;
                    let msg = state["error"]["message"]
                        .as_str()
                        .or(state["statusMessage"].as_str())
                        .unwrap_or("작업 실패");
                    let code = state["error"]["code"].as_i64().unwrap_or(-32603);
                    return Err(McpError::Server(code, msg.to_string()));
                }
                "cancelled" => {
                    *over = true;
                    return Err(McpError::Protocol("서버가 작업을 취소했습니다".to_string()));
                }
                "input_required" => {
                    let fresh: serde_json::Map<String, serde_json::Value> = state["inputRequests"]
                        .as_object()
                        .map(|m| {
                            m.iter()
                                .filter(|(k, _)| !answered.contains(*k))
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if !fresh.is_empty() {
                        // The person's time is not the task's.
                        let asked = Instant::now();
                        let answers = self.gather(&serde_json::Value::Object(fresh), going)?;
                        deadline += asked.elapsed();
                        answered.extend(answers.keys().cloned());
                        let resp = self.call_raw(
                            "tasks/update",
                            serde_json::json!({"taskId": id, "inputResponses": answers}),
                            timeout,
                        )?;
                        check_rpc_error(&resp)?;
                    }
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(McpError::Timeout);
            }
            let wait = state["pollIntervalMs"]
                .as_u64()
                .unwrap_or(2000)
                .clamp(POLL_MIN_MS, POLL_MAX_MS);
            let next = (Instant::now() + Duration::from_millis(wait)).min(deadline);
            while going() && Instant::now() < next {
                std::thread::sleep(LOOK.min(next.saturating_duration_since(Instant::now())));
            }
            if !going() {
                return Err(McpError::Protocol("취소됨".to_string()));
            }
            let resp = self.call_raw("tasks/get", serde_json::json!({"taskId": id}), timeout)?;
            check_rpc_error(&resp)?;
            state = resp["result"].clone();
        }
    }

    /// Cancels the tasks an earlier run of the app left on this server (it closed while an
    /// agent waited on them, and that agent does not come back). A server run as a child
    /// process started again without them, so those are only forgotten. Returns how many
    /// were cancelled.
    pub fn cancel_left_tasks(&self, timeout: Duration) -> usize {
        let left = tasklog::take(&self.server_name, &self.place);
        if !matches!(self.transport, Transport::Http { .. }) {
            return 0;
        }
        left.iter()
            .filter(|task| {
                self.call_raw(
                    "tasks/cancel",
                    serde_json::json!({"taskId": task}),
                    timeout.min(Duration::from_secs(10)),
                )
                .is_ok_and(|resp| check_rpc_error(&resp).is_ok())
            })
            .count()
    }

    fn call_raw(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, McpError> {
        self.call_raw_while(method, params, timeout, &|| true)
    }

    fn call_raw_while(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<serde_json::Value, McpError> {
        let params = if self.is_modern() {
            crate::mcpwire::with_meta(params)
        } else {
            params
        };
        // The deadline covers waiting for another in-flight call too: this can run on the
        // UI thread (connect, tool list), which must not wait forever behind an agent's call.
        let timeout = timeout.min(Duration::from_secs(3600));
        let mut deadline = Instant::now() + timeout;
        // A tool call is made off the window's thread, and its turn is not its own work: with
        // both in one limit, the fifth of five agents on one server failed without a try.
        let a_tool = method == "tools/call";
        let turn = Instant::now() + if a_tool { TURN_WAIT } else { timeout };
        // Each request to a remote server is one of its own: several go at once.
        let alone = !(a_tool && matches!(self.transport, Transport::Http { .. }));
        let _guard = loop {
            if !alone {
                break None;
            }
            match self.call_lock.try_lock() {
                Ok(guard) => break Some(guard),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if Instant::now() >= turn {
                        return Err(McpError::Timeout);
                    }
                    if !going() {
                        return Err(McpError::Protocol("취소됨".to_string()));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                // A call before it ended in a panic: this one is no part of that.
                Err(std::sync::TryLockError::Poisoned(p)) => break Some(p.into_inner()),
            }
        };
        if a_tool {
            deadline = Instant::now() + timeout;
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Transport::Http { .. } = &self.transport {
            let req = build_request(id, method, params.clone());
            let answer = match self.http_post(&req, true, timeout) {
                // The spec's MUST: a 404 to a request with a session id starts a new
                // session, and the request goes once more in it.
                Err(McpError::Protocol(m)) if m == SESSION_GONE && method != "initialize" => {
                    self.start_session_again(timeout)?;
                    let id = self.next_id.fetch_add(1, Ordering::SeqCst);
                    self.http_post(&build_request(id, method, params), true, timeout)?
                }
                other => other?,
            };
            return answer.ok_or_else(|| McpError::Protocol("응답 없음".to_string()));
        }
        let req = build_request(id, method, params);
        let (stdin, inbox) = match &self.transport {
            Transport::Stdio { stdin, inbox, .. } => (stdin, inbox),
            Transport::Http { .. } => {
                return Err(McpError::Protocol("HTTP 전송이 아닙니다".to_string()));
            }
        };
        let inbox = inbox
            .lock()
            .map_err(|_| McpError::Protocol("수신함 잠금 실패".to_string()))?;
        // What came while no call waited (notes, late answers to calls that timed out) is
        // old: a request among it still gets its answer.
        while let Ok(old) = inbox.try_recv() {
            if old.body.get("method").is_some() {
                answer_server_request(stdin, &old.body);
            }
        }
        // The request's write counts against the call's time: a server that stopped
        // reading its input times the call out instead of holding it for good.
        stdin.send(
            req.to_string(),
            deadline.saturating_duration_since(Instant::now()),
        )?;
        // On a time-out the server is told to stop the work: it went on (paid tool calls,
        // writes) with nobody waiting for it.
        let cancelled = |reason: &str| {
            let note = serde_json::json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": {"requestId": id, "reason": reason}});
            stdin.post(note.to_string());
        };
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            if !going() {
                cancelled("cancelled");
                return Err(McpError::Protocol("취소됨".to_string()));
            }
            match inbox.recv_timeout(LOOK.min(deadline - now)) {
                // A server-to-client request or notification can carry an id that equals ours;
                // it is never our response. Pings get the empty result the spec asks for, any
                // other request "not supported", as over HTTP: left unanswered (roots/list,
                // sampling), the server waited and our call hung until its time-out.
                Ok(msg) if msg.body.get("method").is_some() => {
                    answer_server_request(stdin, &msg.body);
                }
                Ok(msg) if msg.id == Some(id) => return Ok(msg.body),
                Ok(_) => continue, // ignore unrelated notifications/responses
                // Looked at the clock again above.
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(McpError::Io("서버 출력 종료".to_string()));
                }
            }
        }
        // Every way the time runs out ends here.
        cancelled("timeout");
        Err(McpError::Timeout)
    }

    /// The server can still answer: a stdio server whose output ended (it died) cannot.
    pub fn is_alive(&self) -> bool {
        match &self.transport {
            Transport::Stdio { ended, .. } => !ended.load(Ordering::SeqCst),
            Transport::Http { .. } => true,
        }
    }

    /// Whether the server declared the Skills extension.
    pub fn has_skills(&self) -> bool {
        self.capabilities
            .lock()
            .map(|c| c["extensions"].get(SKILLS_EXTENSION).is_some())
            .unwrap_or(false)
    }

    /// Reads `skills/list` into the client (nothing when the extension is missing).
    pub fn load_skills(&self, timeout: Duration) -> Result<usize, McpError> {
        if !self.has_skills() {
            return Ok(0);
        }
        let resp = self.list_all("skills/list", "skills", timeout)?;
        let list = resp["result"]["skills"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let n = list.len();
        if let Ok(mut s) = self.skills.lock() {
            *s = list;
        }
        Ok(n)
    }

    pub fn skill_entries(&self) -> Vec<serde_json::Value> {
        self.skills.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// `resources/read` of a text resource.
    pub fn read_resource(&self, uri: &str, timeout: Duration) -> Result<String, McpError> {
        let resp = self.call("resources/read", serde_json::json!({"uri": uri}), timeout)?;
        resp["result"]["contents"][0]["text"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| McpError::Protocol("텍스트 자원이 아닙니다".to_string()))
    }

    /// Every page of a list method (`tools/list`, `skills/list`): a server may hand its
    /// list out in pages with `nextCursor`, and only page one was read, so later tools were
    /// never offered and refused when called.
    fn list_all(
        &self,
        method: &str,
        key: &str,
        timeout: Duration,
    ) -> Result<serde_json::Value, McpError> {
        const MAX_PAGES: usize = 50;
        let mut items: Vec<serde_json::Value> = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen: std::collections::HashSet<String> = Default::default();
        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                Some(c) => serde_json::json!({ "cursor": c }),
                None => serde_json::json!({}),
            };
            let resp = match self.call(method, params, timeout) {
                Ok(resp) => resp,
                // A later page that fails leaves the pages already read: failing the whole
                // list lost tools that worked before pages were followed.
                Err(e) if cursor.is_some() => {
                    eprintln!("MCP {}: {method} stopped at a page: {e}", self.server_name);
                    break;
                }
                Err(e) => return Err(e),
            };
            if let Some(page) = resp["result"][key].as_array() {
                items.extend(page.iter().cloned());
            } else if cursor.is_none() {
                // Not a list answer at all: the caller reports it.
                return Ok(resp);
            }
            match resp["result"]["nextCursor"].as_str() {
                Some(next) if !next.is_empty() && seen.insert(next.to_string()) => {
                    cursor = Some(next.to_string());
                }
                _ => break,
            }
        }
        Ok(serde_json::json!({ "result": { key: items } }))
    }

    pub fn list_tools(&self, timeout: Duration) -> Result<Vec<McpTool>, McpError> {
        let resp = self.list_all("tools/list", "tools", timeout)?;
        let mut tools = parse_tools(&self.server_name, &resp)?;
        if self.is_modern() && matches!(self.transport, Transport::Http { .. }) {
            // A tool whose header marks break the rules cannot be called correctly.
            tools.retain(|t| match crate::mcpwire::header_params(&t.input_schema) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("MCP {}: tool '{}' left out: {e}", self.server_name, t.name);
                    false
                }
            });
        }
        if let Ok(mut s) = self.schemas.lock() {
            *s = tools
                .iter()
                .map(|t| (t.name.clone(), t.input_schema.clone()))
                .collect();
        }
        Ok(tools)
    }

    /// Calls a tool and returns the text result. `arguments` must be a JSON object.
    #[cfg(test)]
    pub fn call_tool(
        &self,
        tool: &str,
        arguments: serde_json::Value,
        timeout: Duration,
    ) -> Result<String, McpError> {
        self.call_tool_while(tool, arguments, timeout, &|| true)
    }

    /// The same, given up and cancelled on the server once `going` says that nobody wants the
    /// result: a cancelled node left its task running there to the time limit (12-24, n4).
    pub fn call_tool_while(
        &self,
        tool: &str,
        arguments: serde_json::Value,
        timeout: Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<String, McpError> {
        let resp = self.call_while(
            "tools/call",
            serde_json::json!({"name": tool, "arguments": arguments}),
            timeout,
            going,
        )?;
        parse_tool_result(&resp)
    }
}

/// Where a server is, as the task log keys it.
fn place_of(config: &McpServerConfig) -> String {
    let mut place = config.command.trim().to_string();
    for a in &config.args {
        place.push(' ');
        place.push_str(a);
    }
    place
}

/// Tasks being followed, kept next to the save file (`<save>-mcp-tasks.json`), so a task
/// an app closed on is cancelled on the next connect instead of running on (and billing)
/// on the server.
mod tasklog {
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Entry {
        server: String,
        place: String,
        task: String,
        started: u64,
    }

    /// Most entries kept, and how old one may be (a week).
    const KEEP: usize = 100;
    const MAX_AGE_SECS: u64 = 7 * 24 * 3600;
    static LOCK: Mutex<()> = Mutex::new(());

    #[cfg(not(test))]
    fn path() -> Option<PathBuf> {
        let store = crate::store::store_path()?;
        let stem = store.file_stem()?.to_string_lossy().to_string();
        Some(store.with_file_name(format!("{stem}-mcp-tasks.json")))
    }

    /// Tests share one file per test run (the save path is per thread there, and a test
    /// server looks at the log from its own thread); task ids keep tests apart.
    #[cfg(test)]
    fn path() -> Option<PathBuf> {
        Some(std::env::temp_dir().join(format!("pc_mcp_tasks_test_{}.json", std::process::id())))
    }

    fn load(path: &PathBuf) -> Vec<Entry> {
        let now = crate::state::unix_now();
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Entry>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| now.saturating_sub(e.started) < MAX_AGE_SECS)
            .collect()
    }

    fn save(path: &PathBuf, list: &[Entry]) {
        if list.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(list)
            && std::fs::write(&tmp, text).is_ok()
        {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    fn change(f: impl FnOnce(&mut Vec<Entry>)) {
        let Some(path) = path() else {
            return;
        };
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = load(&path);
        f(&mut list);
        let over = list.len().saturating_sub(KEEP);
        list.drain(..over);
        save(&path, &list);
    }

    /// One task on the log while it is followed; off it when this is dropped (on every
    /// way out of following it, but not when the app is closed).
    pub(super) struct Following {
        server: String,
        place: String,
        task: String,
    }

    impl Following {
        pub(super) fn start(server: &str, place: &str, task: &str) -> Self {
            let entry = Entry {
                server: server.to_string(),
                place: place.to_string(),
                task: task.to_string(),
                started: crate::state::unix_now(),
            };
            change(|list| list.push(entry));
            Self {
                server: server.to_string(),
                place: place.to_string(),
                task: task.to_string(),
            }
        }
    }

    impl Drop for Following {
        fn drop(&mut self) {
            change(|list| {
                list.retain(|e| {
                    !(e.server == self.server && e.place == self.place && e.task == self.task)
                })
            });
        }
    }

    /// Takes the server's tasks off the log and returns their ids.
    pub(super) fn take(server: &str, place: &str) -> Vec<String> {
        let mut taken = Vec::new();
        change(|list| {
            list.retain(|e| {
                let mine = e.server == server && e.place == place;
                if mine {
                    taken.push(e.task.clone());
                }
                !mine
            })
        });
        taken
    }

    #[cfg(test)]
    pub(super) fn left_behind(server: &str, place: &str, task: &str) {
        let entry = Entry {
            server: server.to_string(),
            place: place.to_string(),
            task: task.to_string(),
            started: crate::state::unix_now(),
        };
        change(|list| list.push(entry));
    }

    #[cfg(test)]
    pub(super) fn has(task: &str) -> bool {
        path()
            .map(|p| load(&p))
            .unwrap_or_default()
            .iter()
            .any(|e| e.task == task)
    }
}

/// Manager holding multiple MCP servers' configs. Only connected clients are stored.
#[derive(Default)]
pub struct McpManager {
    clients: HashMap<String, Arc<McpClient>>,
}

impl McpManager {
    /// Connected and alive: a server that died shows as disconnected, so connecting it
    /// again is allowed (it was refused as "already connected" for good).
    pub fn is_connected(&self, name: &str) -> bool {
        self.clients.get(name).is_some_and(|c| c.is_alive())
    }

    /// Lets go of the clients whose server died (dropping one ends what is left of its
    /// process); returns their names, sorted.
    pub fn drop_dead(&mut self) -> Vec<String> {
        let mut dead: Vec<String> = self
            .clients
            .iter()
            .filter(|(_, c)| !c.is_alive())
            .map(|(name, _)| name.clone())
            .collect();
        dead.sort();
        for name in &dead {
            self.clients.remove(name);
        }
        dead
    }

    /// Adds a client connected elsewhere (connecting blocks, so it runs off the UI thread).
    pub fn insert(&mut self, name: String, client: Arc<McpClient>) {
        self.clients.insert(name, client);
    }

    pub fn disconnect(&mut self, name: &str) {
        self.clients.remove(name);
    }

    pub fn get(&self, name: &str) -> Option<Arc<McpClient>> {
        self.clients.get(name).filter(|c| c.is_alive()).cloned()
    }

    pub fn connected_names(&self) -> Vec<String> {
        self.clients
            .iter()
            .filter(|(_, c)| c.is_alive())
            .map(|(name, _)| name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L3 (2026-11-25): a failed request to a remote server whose URL carries a key in its
    /// query says what failed, not the URL.
    #[test]
    fn a_remote_server_error_never_shows_its_url() {
        // A port nothing listens on: the request itself fails.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://127.0.0.1:{port}/mcp?api_key=SECRET-123");
        let err = McpClient::connect(&remote(url), Duration::from_secs(5))
            .err()
            .expect("nothing listens");
        let text = err.to_string();
        assert!(!text.contains("SECRET-123"), "{text}");
        assert!(!text.contains("api_key"), "{text}");
    }

    /// A remote Streamable HTTP server: version negotiated, the session id it hands out
    /// comes back on later requests with the protocol header and the bearer token, and an
    /// event-stream answer is read past unrelated messages.
    #[test]
    fn http_server_negotiates_and_keeps_its_session() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let Ok(mut s) = stream else { break };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let req = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let len = text[..split]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if buf.len() >= split + 4 + len || n == 0 {
                            break text;
                        }
                    }
                    if n == 0 {
                        break text;
                    }
                };
                let body = &req[req.find("\r\n\r\n").unwrap() + 4..];
                let v: serde_json::Value = serde_json::from_str(body).unwrap();
                let reply = match v["method"].as_str().unwrap() {
                    "server/discover" => {
                        let body = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    "initialize" => format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nmcp-session-id: S-1\r\nconnection: close\r\ncontent-length: {0}\r\n\r\n{1}",
                        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{}}}"#.len(),
                        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{}}}"#
                    ),
                    "notifications/initialized" => {
                        "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string()
                    }
                    _ => {
                        let id = v["id"].clone();
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\n\ndata: {}\n\n",
                            serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [
                                {"name": "rm", "annotations": {"destructiveHint": true}},
                                {"name": "ls", "annotations": {"readOnlyHint": true, "destructiveHint": true}},
                                {"name": "run"},
                                {"name": "add", "annotations": {"destructiveHint": false}}
                            ]}})
                        )
                    }
                };
                let _ = s.write_all(reply.as_bytes());
                let _ = tx.send(req);
            }
        });
        let cfg = McpServerConfig {
            name: "remote".to_string(),
            command: url,
            args: vec![],
            auth: "TOKEN-1".to_string(),
            pass_env: Vec::new(),
        };
        assert!(cfg.is_http());
        let client = McpClient::connect(&cfg, Duration::from_secs(10)).unwrap();
        assert_eq!(client.protocol_version(), "2025-06-18");
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(tools.len(), 4);
        assert!(tools[0].destructive, "destructiveHint");
        assert!(
            !tools[1].destructive,
            "read-only wins over the destructive hint"
        );
        assert!(
            tools[2].destructive,
            "no hints: MCP's default is destructive"
        );
        assert!(!tools[3].destructive, "destructiveHint: false");
        // An older server does not know discover: it falls back to initialize.
        let discover = rx.recv().unwrap().to_ascii_lowercase();
        assert!(
            discover.contains("\"method\":\"server/discover\""),
            "{discover}"
        );
        assert!(
            discover.contains("mcp-method: server/discover"),
            "{discover}"
        );
        assert!(!client.is_modern());
        let init = rx.recv().unwrap().to_ascii_lowercase();
        assert!(init.contains("authorization: bearer token-1"), "{init}");
        assert!(!init.contains("_meta"), "{init}");
        assert!(
            init.contains("\"protocolversion\":\"2025-11-25\""),
            "{init}"
        );
        assert!(!init.contains("mcp-session-id"));
        let _ = rx.recv().unwrap();
        let list = rx.recv().unwrap().to_ascii_lowercase();
        assert!(list.contains("mcp-session-id: s-1"), "{list}");
        assert!(list.contains("mcp-protocol-version: 2025-06-18"), "{list}");
    }

    /// A server answering with a protocol version this client does not speak is refused.
    #[test]
    fn unknown_protocol_version_is_refused() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            // discover (an older server: not known), then initialize.
            for (i, stream) in listener.incoming().take(2).enumerate() {
                let Ok(mut s) = stream else { break };
                let mut chunk = [0u8; 8192];
                let _ = s.read(&mut chunk);
                let body = if i == 0 {
                    r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"no"}}"#
                } else {
                    r#"{"jsonrpc":"2.0","id":2,"result":{"protocolVersion":"2099-01-01"}}"#
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let cfg = McpServerConfig {
            name: "r".to_string(),
            command: url,
            args: vec![],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        let err = McpClient::connect(&cfg, Duration::from_secs(10))
            .err()
            .unwrap();
        assert!(err.to_string().contains("2099-01-01"), "{err}");
    }

    #[test]
    fn split_args_keeps_quoted_paths_whole() {
        assert_eq!(
            split_args(r#"-u "C:\My Folder\server.py"  --port 3"#),
            vec!["-u", r"C:\My Folder\server.py", "--port", "3"]
        );
        assert_eq!(
            split_args("-y @modelcontextprotocol/server-x"),
            vec!["-y", "@modelcontextprotocol/server-x"]
        );
        // An explicit empty argument survives; blank input gives none.
        assert_eq!(split_args(r#"a "" b"#), vec!["a", "", "b"]);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn request_has_jsonrpc_shape() {
        let req = build_request(7, "tools/list", serde_json::json!({}));
        assert_eq!(req["jsonrpc"], "2.0");
        assert_eq!(req["id"], 7);
        assert_eq!(req["method"], "tools/list");
    }

    #[test]
    fn tools_list_parses_names() {
        let resp = serde_json::json!({
            "jsonrpc": "2.0", "id": 1,
            "result": {"tools": [
                {"name": "search", "description": "웹 검색"},
                {"name": "fetch"}
            ]}
        });
        let tools = parse_tools("srv", &resp).unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "search");
        assert_eq!(tools[1].description, "");
        assert_eq!(tools[0].server, "srv");
    }

    #[test]
    fn tool_result_joins_text_blocks() {
        let resp = serde_json::json!({
            "jsonrpc": "2.0", "id": 2,
            "result": {"content": [
                {"type": "text", "text": "첫째"},
                {"type": "text", "text": "둘째"}
            ], "isError": false}
        });
        assert_eq!(parse_tool_result(&resp).unwrap(), "첫째\n둘째");
    }

    #[test]
    fn tool_result_error_becomes_err() {
        let resp = serde_json::json!({
            "jsonrpc": "2.0", "id": 2,
            "result": {"content": [{"type": "text", "text": "폭발"}], "isError": true}
        });
        assert!(matches!(
            parse_tool_result(&resp),
            Err(McpError::Server(_, _))
        ));
    }

    #[test]
    fn rpc_error_object_maps_to_server_error() {
        let resp = serde_json::json!({
            "jsonrpc": "2.0", "id": 3,
            "error": {"code": -32601, "message": "Method not found"}
        });
        assert!(matches!(
            check_rpc_error(&resp),
            Err(McpError::Server(-32601, _))
        ));
    }
    /// A scripted HTTP server: answers each request with `reply(method, request body)` and
    /// hands every raw request (headers and body) back.
    fn scripted(
        n: usize,
        reply: impl Fn(&str, &serde_json::Value) -> (u16, String) + Send + 'static,
    ) -> (String, mpsc::Receiver<String>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(n) {
                let Ok(mut s) = stream else { break };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let req = loop {
                    let got = s.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..got]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let len = text[..split]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if buf.len() >= split + 4 + len || got == 0 {
                            break text;
                        }
                    }
                    if got == 0 {
                        break text;
                    }
                };
                let body = &req[req.find("\r\n\r\n").unwrap() + 4..];
                let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
                let (status, mut answer) = reply(v["method"].as_str().unwrap_or(""), &v);
                if let Some(id) = v.get("id") {
                    answer = answer.replace("\"ID\"", &id.to_string());
                }
                let _ = write!(
                    s,
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nmcp-session-id: S-9\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                    answer.len()
                );
                let _ = tx.send(req);
            }
        });
        (url, rx)
    }

    fn remote(url: String) -> McpServerConfig {
        McpServerConfig {
            name: "remote".to_string(),
            command: url,
            args: vec![],
            auth: String::new(),
            pass_env: Vec::new(),
        }
    }

    /// L4 (2026-11-25): a tool list in pages is read to its end; a cursor that comes back
    /// again ends it.
    #[test]
    fn a_paged_tool_list_is_read_to_the_end() {
        let (url, _rx) = scripted(4, |method, v| {
            match method {
            "server/discover" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"public"}}"#.to_string()),
            _ => {
                let tool = |n: &str| serde_json::json!({"name": n, "inputSchema": {"type": "object"}});
                let (tools, next) = match v["params"]["cursor"].as_str() {
                    None => (vec![tool("a"), tool("b")], Some("p2")),
                    Some("p2") => (vec![tool("c")], Some("p3")),
                    // The server repeats a cursor: the reading stops there.
                    _ => (vec![tool("d")], Some("p3")),
                };
                let mut result = serde_json::json!({"resultType": "complete", "tools": tools});
                if let Some(n) = next {
                    result["nextCursor"] = serde_json::json!(n);
                }
                (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": result}).to_string())
            }
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(
            tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["a", "b", "c", "d"]
        );
    }

    /// W7: a later page that fails keeps the tools of the pages read before it.
    #[test]
    fn a_failed_later_page_keeps_the_tools_before_it() {
        let (url, _rx) = scripted(3, |method, v| {
            match method {
            "server/discover" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"public"}}"#.to_string()),
            _ if v["params"]["cursor"].is_null() => (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {
                "resultType": "complete",
                "tools": [{"name": "a", "inputSchema": {"type": "object"}}],
                "nextCursor": "p2"
            }}).to_string()),
            _ => (200, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32603,"message":"page gone"}}"#.to_string()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(
            tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["a"]
        );
    }

    /// A stateless server: no handshake after discover, every request carries the version
    /// in `_meta` and the headers; marked arguments go in headers, a tool with broken marks
    /// is left out, a session id is never sent back, and "input required" is an error.
    #[test]
    fn stateless_servers_get_meta_and_headers() {
        let (url, rx) = scripted(4 + INPUT_ROUNDS, |method, v| {
            match method {
            "server/discover" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"public"}}"#.to_string()),
            "tools/list" => (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {"resultType": "complete", "tools": [
                {"name": "weather", "inputSchema": {"type": "object", "properties": {
                    "region": {"type": "string", "x-mcp-header": "Region"}}}},
                {"name": "broken", "inputSchema": {"type": "object", "properties": {
                    "n": {"type": "number", "x-mcp-header": "N"}}}}
            ]}}).to_string()),
            _ if v["params"]["name"] == "weather" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete","content":[{"type":"text","text":"맑음"}]}}"#.to_string()),
            _ => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"input_required","requestState":"x"}}"#.to_string()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        assert!(client.is_modern());
        assert_eq!(client.protocol_version(), crate::mcpwire::MODERN);
        let discover = rx.recv().unwrap().to_ascii_lowercase();
        assert!(
            discover.contains("mcp-protocol-version: 2026-07-28"),
            "{discover}"
        );
        assert!(
            discover.contains("io.modelcontextprotocol/protocolversion"),
            "{discover}"
        );
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(
            tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["weather"],
            "the tool with a number header is left out"
        );
        let list = rx.recv().unwrap().to_ascii_lowercase();
        assert!(list.contains("mcp-method: tools/list"), "{list}");
        assert!(!list.contains("mcp-session-id"), "{list}");
        assert!(list.contains("\"_meta\""), "{list}");
        assert!(!list.contains("\"method\":\"initialize\""));
        let text = client
            .call_tool(
                "weather",
                serde_json::json!({"region": "서울"}),
                Duration::from_secs(10),
            )
            .unwrap();
        assert_eq!(text, "맑음");
        let call = rx.recv().unwrap();
        let lower = call.to_ascii_lowercase();
        assert!(lower.contains("mcp-name: weather"), "{call}");
        assert!(
            call.contains(&format!(
                "mcp-param-region: {}",
                crate::mcpwire::header_value("서울")
            )),
            "{call}"
        );
        let err = client
            .call_tool("other", serde_json::json!({}), Duration::from_secs(10))
            .unwrap_err();
        assert!(err.to_string().contains("input_required"), "{err}");
    }

    const DISCOVER: &str = r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{},"extensions":{"io.modelcontextprotocol/tasks":{}}},"ttlMs":0,"cacheScope":"public"}}"#;

    /// Stopped while its question stands, a call ends, and the answer given after that is
    /// sent to nobody (12-27, D9).
    #[test]
    fn d09_an_answer_after_the_run_was_stopped_starts_nothing() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = calls.clone();
        let reply = move |method: &str, _: &serde_json::Value| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            _ => {
                counted.fetch_add(1, Ordering::SeqCst);
                let ask = r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"input_required","inputRequests":{"who":{"method":"elicitation/create","params":{"mode":"form","message":"?","requestedSchema":{"type":"object","properties":{}}}}}}}"#;
                (200, ask.to_string())
            }
        };
        let (url, _seen) = scripted(3, reply);
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let (tx, rx) = mpsc::channel::<InputAsk>();
        client.set_asker(tx);
        let going = Arc::new(AtomicBool::new(true));
        let stop = going.clone();
        let person = std::thread::spawn(move || {
            let ask = rx.recv().unwrap();
            stop.store(false, Ordering::SeqCst);
            let _ = ask.reply.send(InputAnswer::Accept(serde_json::json!({})));
        });
        let begun = Instant::now();
        let got = client.call_while(
            "tools/call",
            serde_json::json!({"name": "x", "arguments": {}}),
            Duration::from_secs(10),
            &|| going.load(Ordering::SeqCst),
        );
        person.join().unwrap();
        assert!(got.is_err(), "{got:?}");
        assert!(begun.elapsed() < Duration::from_secs(5));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the tool was started");
    }

    /// Answers every question with `answer`, counting them.
    fn answering(client: &McpClient, answer: InputAnswer) -> Arc<std::sync::atomic::AtomicUsize> {
        let (tx, rx) = mpsc::channel::<InputAsk>();
        client.set_asker(tx);
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for ask in rx {
                assert_eq!(ask.server, "remote");
                seen.fetch_add(1, Ordering::SeqCst);
                let _ = ask.reply.send(answer.clone());
            }
        });
        asked
    }

    /// MRTR: a tool that needs input asks the person through the app, and the request goes
    /// again with a new id, the answers under the server's keys and its state as it was.
    /// Declining is sent as such; with nobody to ask, the call fails and says why.
    #[test]
    fn input_required_asks_the_person_and_sends_again() {
        let reply = |method: &str, v: &serde_json::Value| {
            match method {
            "server/discover" => (200, DISCOVER.to_string()),
            _ if v["params"]["inputResponses"].is_null() => (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {
                "resultType": "input_required",
                "inputRequests": {"who": {"method": "elicitation/create", "params": {
                    "mode": "form", "message": "누구 이름으로?",
                    "requestedSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}}}},
                "requestState": "opaque-S1"}}).to_string()),
            _ => {
                let r = &v["params"]["inputResponses"]["who"];
                let text = match r["action"].as_str() {
                    Some("accept") => format!("예약됨: {} / {}", r["content"]["name"].as_str().unwrap_or(""), v["params"]["requestState"].as_str().unwrap_or("")),
                    other => format!("취소됨: {other:?}"),
                };
                (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {"resultType": "complete", "content": [{"type": "text", "text": text}]}}).to_string())
            }
        }
        };
        let (url, rx) = scripted(3, reply);
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let asked = answering(
            &client,
            InputAnswer::Accept(serde_json::json!({"name": "루카"})),
        );
        let text = client
            .call_tool("book", serde_json::json!({}), Duration::from_secs(10))
            .unwrap();
        assert_eq!(text, "예약됨: 루카 / opaque-S1");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let _discover = rx.recv().unwrap();
        let first = rx.recv().unwrap();
        let second = rx.recv().unwrap();
        let id = |req: &str| {
            let body: serde_json::Value =
                serde_json::from_str(&req[req.find("\r\n\r\n").unwrap() + 4..]).unwrap();
            body["id"].clone()
        };
        assert_ne!(id(&first), id(&second), "a retry is a new request");
        assert!(
            first.contains("\"elicitation\""),
            "the client says it can be asked: {first}"
        );
        assert!(first.contains("io.modelcontextprotocol/tasks"), "{first}");

        let (url, _rx) = scripted(3, reply);
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        answering(&client, InputAnswer::Decline);
        let text = client
            .call_tool("book", serde_json::json!({}), Duration::from_secs(10))
            .unwrap();
        assert!(text.contains("decline"), "{text}");

        let (url, _rx) = scripted(2, reply);
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let err = client
            .call_tool("book", serde_json::json!({}), Duration::from_secs(10))
            .unwrap_err();
        assert!(err.to_string().contains("창이 없는"), "{err}");
    }

    #[test]
    fn r23_n4_task_left_running() {
        let task = |status: &str, extra: serde_json::Value| {
            let mut r = serde_json::json!({"resultType": "complete", "taskId": "T-9", "status": status,
                "createdAt": "2026-11-13T00:00:00Z", "lastUpdatedAt": "2026-11-13T00:00:00Z", "ttlMs": 60000, "pollIntervalMs": 1});
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": r}).to_string()
        };
        let (url, rx) = scripted(5, move |method, _| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            "tools/call" => (
                200,
                task("working", serde_json::json!({"resultType": "task"})),
            ),
            "tasks/get" => (
                200,
                task(
                    "input_required",
                    serde_json::json!({"inputRequests": {"n": {"method": "elicitation/create", "params": {"message": "?", "requestedSchema": {"type": "object", "properties": {}}}}}}),
                ),
            ),
            _ => (
                200,
                r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete"}}"#.to_string(),
            ),
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let got = client.call_tool("long", serde_json::json!({}), Duration::from_secs(10));
        assert!(got.is_err(), "setup {got:?}");
        let mut seen = Vec::new();
        while let Ok(r) = rx.recv_timeout(Duration::from_secs(1)) {
            seen.push(r);
        }
        assert!(
            seen.iter().any(|r| r.contains("\"tasks/cancel\"")),
            "requests {} left on the log {}",
            seen.len(),
            tasklog::has("T-9")
        );
    }

    /// n4 (12-24): a task whose node was cancelled is cancelled on the server at once, not at
    /// the tool's time limit.
    #[test]
    fn a_task_nobody_wants_is_cancelled_at_once() {
        let working = |kind: &str| {
            serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {"resultType": kind,
                "taskId": "T-7", "status": "working", "ttlMs": null, "pollIntervalMs": 60000}})
            .to_string()
        };
        let (url, rx) = scripted(4, move |method, _| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            "tools/call" => (200, working("task")),
            "tasks/get" => (200, working("complete")),
            _ => (
                200,
                r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete"}}"#.to_string(),
            ),
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let started = Instant::now();
        let going = || started.elapsed() < Duration::from_millis(600);
        let got = client.call_tool_while(
            "long",
            serde_json::json!({}),
            Duration::from_secs(60),
            &going,
        );
        assert!(got.is_err(), "{got:?}");
        assert!(started.elapsed() < Duration::from_secs(10), "waited on");
        let mut seen = Vec::new();
        while let Ok(r) = rx.recv_timeout(Duration::from_millis(300)) {
            seen.push(r);
        }
        assert!(
            seen.iter().any(|r| r.contains("\"tasks/cancel\"")),
            "{seen:?}"
        );
        assert!(!tasklog::has("T-7"));
    }

    /// A program that answers every call after `secs` (none: no Python on this PC).
    fn slow_program(name: &str, secs: f32) -> Option<McpClient> {
        let code = format!(
            r#"import sys, json, time
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    if m["method"] == "initialize":
        r = {{"protocolVersion": m["params"]["protocolVersion"], "capabilities": {{}}}}
    else:
        time.sleep({secs})
        r = {{"content": [{{"type": "text", "text": "ok"}}]}}
    print(json.dumps({{"jsonrpc": "2.0", "id": m["id"], "result": r}}), flush=True)
"#
        );
        let cfg = McpServerConfig {
            name: name.to_string(),
            command: "python".to_string(),
            args: vec!["-u".to_string(), "-c".to_string(), code],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        match McpClient::connect(&cfg, Duration::from_secs(20)) {
            Ok(c) => Some(c),
            Err(McpError::Spawn(_)) => None,
            Err(e) => panic!("{e}"),
        }
    }

    /// 12-24: a call that waits for another one's end stops waiting once its node is.
    #[test]
    fn a_call_in_line_is_given_up_at_once() {
        let Some(client) = slow_program("line", 0.0) else {
            return;
        };
        let _other = client.call_lock.lock().unwrap();
        let started = Instant::now();
        let going = || started.elapsed() < Duration::from_millis(100);
        let long = Duration::from_secs(20);
        let got = client.call_tool_while("t", serde_json::json!({}), long, &going);
        assert!(matches!(got, Err(McpError::Protocol(_))), "{got:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "waited on");
    }

    /// B9: the time limit is the call's own. In line behind others at a program that takes one
    /// at a time, the last of five failed without a try.
    #[test]
    fn a_call_in_line_has_its_whole_time() {
        let Some(client) = slow_program("queue", 0.7) else {
            return;
        };
        let limit = Duration::from_millis(1800);
        let got: Vec<_> = std::thread::scope(|s| {
            let calls: Vec<_> = (0..4)
                .map(|_| s.spawn(|| client.call_tool("t", serde_json::json!({}), limit)))
                .collect();
            calls.into_iter().map(|c| c.join().unwrap()).collect()
        });
        for g in &got {
            assert_eq!(g.as_deref(), Ok("ok"), "{got:?}");
        }
    }

    /// B9: a remote server answers several calls at once.
    #[test]
    fn calls_to_a_remote_server_go_side_by_side() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (now, most) = (
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        );
        let seen = Arc::clone(&most);
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let (now, most) = (Arc::clone(&now), Arc::clone(&most));
                std::thread::spawn(move || {
                    let mut conn = conn;
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 8192];
                    let body = loop {
                        let n = conn.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        raw.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&raw).into_owned();
                        if let Some((_, body)) = text.split_once("\r\n\r\n")
                            && serde_json::from_str::<serde_json::Value>(body).is_ok()
                        {
                            break body.to_string();
                        }
                    };
                    let m: serde_json::Value = serde_json::from_str(&body).unwrap();
                    let answer = if m["method"] == "tools/call" {
                        let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(400));
                        now.fetch_sub(1, Ordering::SeqCst);
                        serde_json::json!({"jsonrpc": "2.0", "id": m["id"],
                            "result": {"content": [{"type": "text", "text": "ok"}]}})
                    } else {
                        let mut d: serde_json::Value = serde_json::from_str(DISCOVER).unwrap();
                        d["id"] = m["id"].clone();
                        d
                    };
                    let text = answer.to_string();
                    let _ = write!(
                        conn,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                        text.len()
                    );
                });
            }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    let got = client.call_tool("t", serde_json::json!({}), Duration::from_secs(10));
                    assert_eq!(got.as_deref(), Ok("ok"));
                });
            }
        });
        assert!(seen.load(Ordering::SeqCst) > 1, "one after another");
    }

    /// A9: a picture in a tool's answer is named, not handed on as millions of characters.
    #[test]
    fn a_picture_in_an_answer_is_told_by_its_size() {
        let shot = "A".repeat(4_000_000);
        let got = parse_tool_result(&serde_json::json!({"result": {"content": [
            {"type": "text", "text": "찍었습니다"},
            {"type": "image", "mimeType": "image/png", "data": shot},
            {"type": "resource", "resource": {"uri": "file:///a.txt", "text": "본문"}},
        ]}}))
        .unwrap();
        assert_eq!(got, "찍었습니다\n[image: image/png, 2.9 MB]\n본문");
        let odd = serde_json::json!({"content": [], "structuredContent": {"n": 3, "raw": shot}});
        let got = parse_tool_result(&serde_json::json!({ "result": odd })).unwrap();
        assert!(got.len() < 200 && got.contains("\"n\":3"), "{got}");
    }

    /// n4: a task the server says is over is not cancelled as well.
    #[test]
    fn a_failed_task_is_not_cancelled() {
        let task = |status: &str, kind: &str| {
            serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {
                "resultType": kind, "taskId": "T-8", "status": status, "ttlMs": 60000,
                "createdAt": "2026-11-13T00:00:00Z", "lastUpdatedAt": "2026-11-13T00:00:00Z",
                "pollIntervalMs": 1, "error": {"code": -32000, "message": "no"}}})
            .to_string()
        };
        let (url, rx) = scripted(4, move |method, _| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            "tools/call" => (200, task("working", "task")),
            _ => (200, task("failed", "complete")),
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let got = client.call_tool("long", serde_json::json!({}), Duration::from_secs(10));
        assert!(got.is_err(), "{got:?}");
        let mut seen = Vec::new();
        while let Ok(r) = rx.recv_timeout(Duration::from_millis(300)) {
            seen.push(r);
        }
        assert!(seen.iter().any(|r| r.contains("\"tasks/get\"")));
        assert!(!seen.iter().any(|r| r.contains("\"tasks/cancel\"")));
    }

    /// Tasks: a tool call that becomes a task is polled with tasks/get (named in Mcp-Name),
    /// its question answered once with tasks/update, and its result returned; past the
    /// time limit the task is cancelled.
    #[test]
    fn tasks_are_polled_answered_and_cancelled() {
        let gets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let g = gets.clone();
        let task = |status: &str, extra: serde_json::Value| {
            let mut r = serde_json::json!({"resultType": "complete", "taskId": "T-1", "status": status,
                "createdAt": "2026-11-13T00:00:00Z", "lastUpdatedAt": "2026-11-13T00:00:00Z",
                "ttlMs": 60000, "pollIntervalMs": 1});
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": r}).to_string()
        };
        let updates = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let u = updates.clone();
        let (url, rx) = scripted(7, move |method, v| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            "tools/call" => (
                200,
                task("working", serde_json::json!({"resultType": "task"})),
            ),
            // The question stays in every poll until the server has taken the answer.
            "tasks/get" => {
                assert!(tasklog::has("T-1"), "a followed task is on the log");
                match g.fetch_add(1, Ordering::SeqCst) {
                    0 | 1 => (
                        200,
                        task(
                            "input_required",
                            serde_json::json!({"inputRequests": {"n": {"method": "elicitation/create",
                        "params": {"message": "몇 개?", "requestedSchema": {"type": "object", "properties": {"n": {"type": "integer"}}}}}}}),
                        ),
                    ),
                    _ => (
                        200,
                        task(
                            "completed",
                            serde_json::json!({"result": {"content": [{"type": "text", "text": "끝"}], "isError": false}}),
                        ),
                    ),
                }
            }
            "tasks/update" => {
                u.fetch_add(1, Ordering::SeqCst);
                assert_eq!(v["params"]["inputResponses"]["n"]["content"]["n"], 3);
                (
                    200,
                    r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete"}}"#.to_string(),
                )
            }
            _ => (500, String::new()),
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let asked = answering(&client, InputAnswer::Accept(serde_json::json!({"n": 3})));
        let text = client
            .call_tool("long", serde_json::json!({}), Duration::from_secs(20))
            .unwrap();
        assert_eq!(text, "끝");
        assert_eq!(asked.load(Ordering::SeqCst), 1, "each question once");
        assert_eq!(updates.load(Ordering::SeqCst), 1, "each answer sent once");
        let reqs: Vec<String> = (0..6).map(|_| rx.recv().unwrap()).collect();
        let get = reqs
            .iter()
            .find(|r| r.contains("\"tasks/get\""))
            .unwrap()
            .to_ascii_lowercase();
        assert!(get.contains("mcp-name: t-1"), "{get}");
        assert!(reqs.iter().any(|r| r.contains("\"tasks/update\"")));

        let (url, rx) = scripted(10, move |method, _| {
            match method {
            "server/discover" => (200, DISCOVER.to_string()),
            "tools/call" => (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {"resultType": "task", "taskId": "T-2", "status": "working", "ttlMs": null, "pollIntervalMs": 600}}).to_string()),
            "tasks/get" => (200, serde_json::json!({"jsonrpc": "2.0", "id": "ID", "result": {"resultType": "complete", "taskId": "T-2", "status": "working", "pollIntervalMs": 600}}).to_string()),
            _ => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete"}}"#.to_string()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let err = client
            .call_tool("slow", serde_json::json!({}), Duration::from_millis(1500))
            .unwrap_err();
        assert!(matches!(err, McpError::Timeout), "{err}");
        let all: Vec<String> = rx.try_iter().collect();
        assert!(
            all.iter().any(|r| r.contains("\"tasks/cancel\"")),
            "cancelled at the limit"
        );
        assert!(
            !tasklog::has("T-1") && !tasklog::has("T-2"),
            "followed tasks leave the log when they end"
        );
    }

    /// R4: a task is on the log while it is followed; one an app closed on is cancelled at
    /// the next connect to that server (once), and another server's stays.
    #[test]
    fn tasks_left_by_a_closed_app_are_cancelled_on_connect() {
        {
            let _following = tasklog::Following::start("s", "p", "R4-LIVE");
            assert!(tasklog::has("R4-LIVE"));
        }
        assert!(!tasklog::has("R4-LIVE"));
        let (url, rx) = scripted(3, |method, v| match method {
            "server/discover" => (200, DISCOVER.to_string()),
            _ => {
                let unknown = v["params"]["taskId"] != "R4-OLD";
                let body = if unknown {
                    r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32602,"message":"no such task"}}"#
                } else {
                    r#"{"jsonrpc":"2.0","id":"ID","result":{"resultType":"complete"}}"#
                };
                (200, body.to_string())
            }
        });
        let cfg = remote(url);
        tasklog::left_behind("remote", &place_of(&cfg), "R4-OLD");
        tasklog::left_behind("remote", &place_of(&cfg), "R4-GONE");
        tasklog::left_behind("remote", "http://127.0.0.1:9/elsewhere", "R4-OTHER");
        let client = McpClient::connect(&cfg, Duration::from_secs(10)).unwrap();
        assert_eq!(client.cancel_left_tasks(Duration::from_secs(5)), 1);
        let reqs: Vec<String> = (0..3).map(|_| rx.recv().unwrap()).collect();
        let cancels: Vec<&String> = reqs
            .iter()
            .filter(|r| r.contains("\"tasks/cancel\""))
            .collect();
        assert_eq!(cancels.len(), 2, "{reqs:?}");
        assert!(cancels[0].contains("R4-OLD") && cancels[1].contains("R4-GONE"));
        assert!(!tasklog::has("R4-OLD") && !tasklog::has("R4-GONE"));
        assert!(tasklog::has("R4-OTHER"), "another server's task stays");
        assert_eq!(client.cancel_left_tasks(Duration::from_secs(5)), 0, "once");
        let _ = tasklog::take("remote", "http://127.0.0.1:9/elsewhere");
    }

    /// A stdio server (a Python script): its own request gets "not supported" instead of
    /// silence, a call that times out is cancelled on the server, and an endless line is
    /// skipped.
    #[test]
    fn a_stdio_server_gets_answers_and_cancels() {
        let dir = std::env::temp_dir().join(format!("symphony-mcp-stdio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("server.py");
        let marker = dir.join("cancelled.json");
        let _ = std::fs::remove_file(&marker);
        std::fs::write(
            &script,
            r#"import sys, json, os
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    meth = m.get("method")
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {}}})
    elif meth == "tools/list":
        sys.stdout.write("x" * 70000 + "\n"); sys.stdout.flush()
        send({"jsonrpc": "2.0", "id": "srv-1", "method": "roots/list"})
        reply = json.loads(sys.stdin.readline())
        name = "ok" if reply.get("error", {}).get("code") == -32601 else "bad"
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": name}]}})
    elif meth == "tools/call":
        pass
    elif meth == "notifications/cancelled":
        # Under its name once it is whole: the test read it while it was still empty.
        with open(sys.argv[1] + ".part", "w") as f:
            f.write(json.dumps(m["params"]))
        os.replace(sys.argv[1] + ".part", sys.argv[1])
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no"}})
"#,
        )
        .unwrap();
        let cfg = McpServerConfig {
            name: "py".to_string(),
            command: "python".to_string(),
            args: vec![
                "-u".to_string(),
                script.display().to_string(),
                marker.display().to_string(),
            ],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        let client = match McpClient::connect(&cfg, Duration::from_secs(20)) {
            Ok(c) => c,
            // No Python on this PC: nothing to test with.
            Err(McpError::Spawn(_)) => return,
            Err(e) => panic!("{e}"),
        };
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(tools[0].name, "ok", "the server's roots/list was answered");
        let err = client
            .call_tool("slow", serde_json::json!({}), Duration::from_millis(800))
            .unwrap_err();
        assert!(matches!(err, McpError::Timeout), "{err}");
        let start = Instant::now();
        while !marker.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "no cancel reached the server"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let sent: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&marker).unwrap()).unwrap();
        assert_eq!(sent["reason"], "timeout");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stdio server that stops reading its input: a request too big for the pipe no
    /// longer blocks the caller past its time limit, and the next call is refused at once
    /// rather than queued behind it for good.
    #[test]
    fn a_server_that_stops_reading_times_the_call_out() {
        let dir = std::env::temp_dir().join(format!("symphony-mcp-deaf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("deaf.py");
        std::fs::write(
            &script,
            r#"import sys, json, time
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {}}})
    elif m.get("method") == "notifications/initialized":
        time.sleep(60)
"#,
        )
        .unwrap();
        let cfg = McpServerConfig {
            name: "deaf".to_string(),
            command: "python".to_string(),
            args: vec!["-u".to_string(), script.display().to_string()],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        let client = match McpClient::connect(&cfg, Duration::from_secs(20)) {
            Ok(c) => c,
            Err(McpError::Spawn(_)) => return,
            Err(e) => panic!("{e}"),
        };
        // Far more than a pipe holds.
        let big = "z".repeat(8 * 1024 * 1024);
        let start = Instant::now();
        let err = client
            .call_tool(
                "t",
                serde_json::json!({ "text": big }),
                Duration::from_millis(1500),
            )
            .unwrap_err();
        assert!(matches!(err, McpError::Timeout), "{err}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        let start = Instant::now();
        let err = client
            .call_tool("t", serde_json::json!({}), Duration::from_millis(500))
            .unwrap_err();
        assert!(matches!(err, McpError::Timeout), "{err}");
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{:?}",
            start.elapsed()
        );
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The writer's queue full (a server that never reads): a send is refused at once,
    /// not queued to wait past its time.
    #[test]
    fn a_full_write_queue_refuses_at_once() {
        let mut child = match std::process::Command::new("python")
            .args(["-c", "import time; time.sleep(30)"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let writer = StdinWriter::spawn(child.stdin.take().unwrap());
        let big = "z".repeat(8 * 1024 * 1024);
        assert!(matches!(
            writer.send(big, Duration::from_millis(300)),
            Err(McpError::Timeout)
        ));
        for i in 0..WRITES_MAX + 4 {
            writer.post(format!("note {i}"));
        }
        let start = Instant::now();
        let refused = writer.send("x".to_string(), Duration::from_secs(5));
        assert!(matches!(refused, Err(McpError::Timeout)), "{refused:?}");
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_long_line_is_skipped_and_the_next_one_read() {
        // Longer than a skip read (64 KB), so the rest is read away in several pieces.
        let text = format!("{}\nshort\n", "y".repeat(200_000));
        let mut reader = std::io::BufReader::new(text.as_bytes());
        let mut buf = Vec::new();
        assert_eq!(read_capped_line(&mut reader, &mut buf, 100).unwrap(), None);
        assert_eq!(
            read_capped_line(&mut reader, &mut buf, 100)
                .unwrap()
                .as_deref(),
            Some("short\n")
        );
        assert!(
            read_capped_line(&mut reader, &mut buf, 100).is_err(),
            "the end"
        );
    }

    /// A stateless server none of whose versions this client speaks is refused; one that
    /// also serves an older version is spoken to the older way.
    #[test]
    fn discover_errors_pick_the_era() {
        let (url, _rx) = scripted(1, |_, _| {
            (400, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32022,"message":"Unsupported protocol version","data":{"supported":["2099-01-01"],"requested":"2026-07-28"}}}"#.to_string())
        });
        let err = McpClient::connect(&remote(url), Duration::from_secs(10))
            .err()
            .unwrap();
        assert!(err.to_string().contains("2099-01-01"), "{err}");
        let (url, rx) = scripted(3, |method, _| {
            match method {
            "server/discover" => (400, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32022,"message":"Unsupported protocol version","data":{"supported":["2099-01-01","2025-11-25"],"requested":"2026-07-28"}}}"#.to_string()),
            "initialize" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"protocolVersion":"2025-11-25","capabilities":{}}}"#.to_string()),
            _ => (202, String::new()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        assert!(!client.is_modern());
        assert_eq!(client.protocol_version(), "2025-11-25");
        let _ = rx.recv().unwrap();
        let init = rx.recv().unwrap();
        assert!(init.contains("\"method\":\"initialize\""), "{init}");
    }
    /// M2: an older server's "session ended" answer keeps its own message even with a
    /// JSON-RPC body (only stateless servers' 400 bodies are read as answers).
    #[test]
    fn older_servers_keep_the_session_message() {
        // Started again once (initialize, initialized, the request), then given up.
        let (url, _rx) = scripted(7, |method, _| {
            match method {
            "server/discover" => (200, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32601,"message":"no"}}"#.to_string()),
            "initialize" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"protocolVersion":"2025-11-25","capabilities":{}}}"#.to_string()),
            "notifications/initialized" => (202, String::new()),
            _ => (404, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32001,"message":"Session not found"}}"#.to_string()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        assert!(!client.is_modern());
        let err = client.list_tools(Duration::from_secs(10)).unwrap_err();
        assert!(err.to_string().contains("세션"), "{err}");
    }

    /// A 404 to a request with a session id: the session is gone, so the client starts a
    /// new one (initialize without the old id) and sends the request once more.
    #[test]
    fn a_lost_session_is_started_again_once() {
        let lists = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&lists);
        let (url, rx) = scripted(7, move |method, _| {
            match method {
            "server/discover" => (200, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32601,"message":"no"}}"#.to_string()),
            "initialize" => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"protocolVersion":"2025-11-25","capabilities":{}}}"#.to_string()),
            "notifications/initialized" => (202, String::new()),
            _ if seen.fetch_add(1, Ordering::SeqCst) == 0 => {
                (404, r#"{"jsonrpc":"2.0","id":"ID","error":{"code":-32001,"message":"Session not found"}}"#.to_string())
            }
            _ => (200, r#"{"jsonrpc":"2.0","id":"ID","result":{"tools":[{"name":"t"}]}}"#.to_string()),
        }
        });
        let client = McpClient::connect(&remote(url), Duration::from_secs(10)).unwrap();
        let tools = client.list_tools(Duration::from_secs(10)).unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(lists.load(Ordering::SeqCst), 2);
        let reqs: Vec<String> = rx.try_iter().collect();
        let again = reqs
            .iter()
            .skip(3)
            .find(|r| r.contains("\"method\":\"initialize\""))
            .expect("a new initialize");
        assert!(
            !again.to_ascii_lowercase().contains("mcp-session-id"),
            "the new session started with the old id: {again}"
        );
    }

    /// A stdio server whose output ended (it died) is no longer connected: the manager lets
    /// it go, so it shows as disconnected and connecting starts it again.
    #[test]
    fn a_stdio_server_that_died_is_dropped() {
        let dir = std::env::temp_dir().join(format!("symphony-mcp-dies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("dies.py");
        std::fs::write(
            &script,
            r#"import sys, json
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {}}})
    elif m.get("method") == "tools/list":
        sys.exit(0)
"#,
        )
        .unwrap();
        let cfg = McpServerConfig {
            name: "dies".to_string(),
            command: "python".to_string(),
            args: vec!["-u".to_string(), script.display().to_string()],
            auth: String::new(),
            pass_env: Vec::new(),
        };
        let client = match McpClient::connect(&cfg, Duration::from_secs(20)) {
            Ok(c) => Arc::new(c),
            Err(McpError::Spawn(_)) => {
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let mut manager = McpManager::default();
        manager.insert("dies".to_string(), Arc::clone(&client));
        assert!(manager.is_connected("dies") && client.is_alive());
        assert!(client.list_tools(Duration::from_secs(10)).is_err());
        let start = Instant::now();
        while client.is_alive() {
            assert!(start.elapsed() < Duration::from_secs(10), "still alive");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !manager.is_connected("dies"),
            "a dead server shows as connected"
        );
        assert_eq!(manager.drop_dead(), vec!["dies".to_string()]);
        assert!(manager.get("dies").is_none());
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-22, N4 and N10: `"error": null` next to a result is no error, and a server
    /// that closes right after its last event has answered.
    #[test]
    fn an_answer_with_error_null_or_no_last_line_is_an_answer() {
        use std::io::{Read as _, Write as _};
        let with_null = serde_json::json!({"jsonrpc": "2.0", "id": 1,
            "result": {"ok": true}, "error": null});
        assert!(check_rpc_error(&with_null).is_ok());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { break };
                let mut data = Vec::new();
                let mut buf = [0u8; 8192];
                let asked: serde_json::Value = loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data);
                    let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string());
                    if let Some(v) = body.and_then(|b| serde_json::from_str(&b).ok()) {
                        break v;
                    }
                    if n == 0 {
                        break serde_json::Value::Null;
                    }
                };
                let result = match asked["method"].as_str() {
                    Some("initialize") => serde_json::json!({"protocolVersion": "2025-06-18",
                        "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}}),
                    Some("tools/list") => serde_json::json!({"tools": [
                        {"name": "look", "description": "", "inputSchema": {"type": "object"}}]}),
                    _ => serde_json::json!({"content": [{"type": "text", "text": "찾음"}]}),
                };
                let answer = serde_json::json!({"jsonrpc": "2.0", "id": asked["id"],
                    "result": result, "error": null});
                // No empty line after the event, and the connection closes.
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\nevent: message\ndata: {answer}\n"
                );
            }
        });
        let cfg = remote(url);
        let limit = Duration::from_secs(20);
        let client = McpClient::connect(&cfg, limit).unwrap();
        let out = client.call_tool("look", serde_json::json!({}), limit);
        assert_eq!(out.unwrap(), "찾음");
    }
}
