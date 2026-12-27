//! OpenTelemetry export: each finished node run becomes one span, sent as OTLP/HTTP JSON
//! to the collector set in the settings (e.g. `http://localhost:4318/v1/traces`).
//!
//! Model calls carry the GenAI semantic-convention attributes (`gen_ai.operation.name`,
//! `gen_ai.provider.name`, `gen_ai.request.model`, `gen_ai.usage.*`); every span also has
//! the node's id, title and mode. A batch is one trace under a run span
//! (`invoke_agent symphony-canvas`) with its nodes as children; an agent node is an
//! `invoke_agent` span whose tool calls are `execute_tool <tool>` children. Sending happens
//! on a background thread and never holds up the app; a collector that is down only loses
//! spans. Prompts and outputs are not exported; tool arguments and results only when the
//! settings say so.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::llm::Usage;
use crate::store::Provider;

/// Version of the GenAI semantic conventions the spans follow. They are still marked
/// Development and moved to their own repository with 1.42; names may change.
pub const GENAI_SEMCONV: &str = "1.42.0";

/// `gen_ai.agent.name` of a whole run.
pub const RUN_AGENT: &str = "symphony-canvas";

const KIND_INTERNAL: u8 = 1;
const KIND_CLIENT: u8 = 3;

/// One finished node run.
pub struct NodeSpan {
    pub trace_id: String,
    pub span_id: String,
    /// The run span of its batch.
    pub parent: Option<String>,
    /// An agent node: `invoke_agent`, the parent of its tool calls.
    pub agent: bool,
    pub node_id: usize,
    pub title: String,
    pub mode: &'static str,
    /// Set for model calls.
    pub model: Option<String>,
    pub provider: Provider,
    pub usage: Option<Usage>,
    pub elapsed: Duration,
    /// Error text when the run failed.
    pub error: Option<String>,
    /// Skills the run carried, as `name@digest-prefix`.
    pub skills: Vec<String>,
}

/// Random lowercase hex of `bytes` bytes (trace ids 16, span ids 8).
pub fn random_hex(bytes: usize) -> String {
    use std::hash::BuildHasher;
    let mut out = String::new();
    let mut i = 0u64;
    while out.len() < bytes * 2 {
        let n = std::collections::hash_map::RandomState::new().hash_one((
            i,
            SystemTime::now(),
            std::process::id(),
        ));
        out.push_str(&format!("{n:016x}"));
        i += 1;
    }
    out.truncate(bytes * 2);
    out
}

/// `gen_ai.provider.name` values of the semantic conventions.
fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Mock => "mock",
        Provider::Meta => "meta",
        Provider::Claude => "anthropic",
        Provider::Gemini => "gcp.gemini",
        Provider::DeepSeek => "deepseek",
        Provider::Local => "ollama",
        Provider::OpenAi => "openai",
        Provider::Gnani => "gnani",
    }
}

fn attr_str(key: &str, value: &str) -> serde_json::Value {
    serde_json::json!({"key": key, "value": {"stringValue": value}})
}

fn attr_int(key: &str, value: u64) -> serde_json::Value {
    // OTLP JSON carries 64-bit integers as strings.
    serde_json::json!({"key": key, "value": {"intValue": value.to_string()}})
}

/// Nanoseconds since the Unix epoch.
pub fn now_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

/// One span of OTLP JSON.
#[allow(clippy::too_many_arguments)]
fn span_json(
    trace_id: &str,
    span_id: &str,
    parent: Option<&str>,
    name: String,
    kind: u8,
    (start, end): (u128, u128),
    attrs: Vec<serde_json::Value>,
    error: Option<&str>,
) -> serde_json::Value {
    let status = match error {
        Some(e) => {
            serde_json::json!({"code": 2, "message": e.chars().take(300).collect::<String>()})
        }
        None => serde_json::json!({"code": 1}),
    };
    let mut s = serde_json::json!({
        "traceId": trace_id,
        "spanId": span_id,
        "name": name,
        "kind": kind,
        "startTimeUnixNano": start.to_string(),
        "endTimeUnixNano": end.to_string(),
        "attributes": attrs,
        "status": status,
    });
    if let Some(p) = parent {
        s["parentSpanId"] = serde_json::json!(p);
    }
    s
}

/// The export body around one span.
fn body_of(span: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "resourceSpans": [{
            "resource": {"attributes": [attr_str("service.name", "symphony-canvas")]},
            "scopeSpans": [{
                "scope": {
                    "name": "symphony-canvas",
                    "version": env!("CARGO_PKG_VERSION"),
                    "attributes": [attr_str("symphony.genai_semconv", GENAI_SEMCONV)],
                },
                "spans": [span]
            }]
        }]
    })
}

/// A whole batch: the parent of its node spans.
pub struct RunSpan {
    pub trace_id: String,
    pub span_id: String,
    pub start_ns: u128,
    pub run_id: String,
    pub scope: String,
    pub nodes: usize,
    pub failed: usize,
    /// Ended by a person or a closing app rather than running out.
    pub stopped: Option<&'static str>,
}

pub fn run_body(run: &RunSpan) -> serde_json::Value {
    let attrs = vec![
        attr_str("gen_ai.operation.name", "invoke_agent"),
        attr_str("gen_ai.agent.name", RUN_AGENT),
        attr_str("symphony.run.id", &run.run_id),
        attr_str("symphony.run.scope", &run.scope),
        attr_int("symphony.run.nodes", run.nodes as u64),
        attr_int("symphony.run.failed", run.failed as u64),
    ];
    let error = match (run.stopped, run.failed) {
        (Some(why), _) => Some(why.to_string()),
        (None, 0) => None,
        (None, n) => Some(format!("{n} node(s) failed")),
    };
    body_of(span_json(
        &run.trace_id,
        &run.span_id,
        None,
        format!("invoke_agent {RUN_AGENT}"),
        KIND_INTERNAL,
        (run.start_ns, now_ns()),
        attrs,
        error.as_deref(),
    ))
}

/// One tool call of an agent node.
pub struct ToolSpan {
    pub trace_id: String,
    pub parent: String,
    pub server: String,
    pub tool: String,
    pub start_ns: u128,
    pub end_ns: u128,
    pub error: Option<String>,
    /// Arguments and result, only when the settings let content out.
    pub content: Option<(String, String)>,
}

/// Longest tool argument or result text exported.
const CONTENT_MAX: usize = 4000;

pub fn tool_body(call: &ToolSpan) -> serde_json::Value {
    let mut attrs = vec![
        attr_str("gen_ai.operation.name", "execute_tool"),
        attr_str("gen_ai.tool.name", &call.tool),
        attr_str("gen_ai.tool.type", "extension"),
        attr_str("symphony.tool.server", &call.server),
    ];
    if let Some((args, result)) = &call.content {
        let cut = |s: &str| s.chars().take(CONTENT_MAX).collect::<String>();
        attrs.push(attr_str("gen_ai.tool.call.arguments", &cut(args)));
        attrs.push(attr_str("gen_ai.tool.call.result", &cut(result)));
    }
    if call.error.is_some() {
        attrs.push(attr_str("error.type", "tool_error"));
    }
    // The error is the tool's answer, and can quote what it was given: with contents off it
    // stays here as they do (12-22, N8).
    let error = match (&call.error, &call.content) {
        (Some(_), None) => Some("tool_error"),
        (e, _) => e.as_deref(),
    };
    body_of(span_json(
        &call.trace_id,
        &random_hex(8),
        Some(&call.parent),
        format!("execute_tool {}", call.tool),
        KIND_INTERNAL,
        (call.start_ns, call.end_ns.max(call.start_ns)),
        attrs,
        error,
    ))
}

/// An agent's tools, each call exported as an `execute_tool` span under the agent's span.
pub struct TracedTools<'a> {
    pub inner: &'a dyn crate::agent::ToolBackend,
    pub endpoint: String,
    /// The exporter's headers (see `parse_headers`).
    pub headers: String,
    pub trace_id: String,
    pub parent: String,
    pub content: bool,
}

impl crate::agent::ToolBackend for TracedTools<'_> {
    fn catalog(&self) -> Vec<crate::agent::AgentTool> {
        self.inner.catalog()
    }

    fn call_while(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
        timeout: Duration,
        going: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let shown_args = self.content.then(|| args.to_string());
        let start_ns = now_ns();
        let out = self.inner.call_while(server, tool, args, timeout, going);
        let span = ToolSpan {
            trace_id: self.trace_id.clone(),
            parent: self.parent.clone(),
            server: server.to_string(),
            tool: tool.to_string(),
            start_ns,
            end_ns: now_ns(),
            error: out.as_ref().err().cloned(),
            content: shown_args.map(|a| {
                let r = match &out {
                    Ok(r) => r.clone(),
                    Err(e) => e.clone(),
                };
                (a, r)
            }),
        };
        send(&self.endpoint, &self.headers, tool_body(&span));
        out
    }
}

/// The OTLP/HTTP JSON body for one span ending now.
pub fn otlp_body(span: &NodeSpan) -> serde_json::Value {
    let end = now_ns();
    let start = end.saturating_sub(span.elapsed.as_nanos());
    let mut attrs = vec![
        attr_int("symphony.node.id", span.node_id as u64),
        attr_str("symphony.node.title", &span.title),
        attr_str("symphony.node.mode", span.mode),
    ];
    if !span.skills.is_empty() {
        // The GenAI agent conventions' skill attributes are still in development.
        attrs.push(attr_str("symphony.skills", &span.skills.join(",")));
    }
    let name = match &span.model {
        Some(model) => {
            let op = if span.agent { "invoke_agent" } else { "chat" };
            attrs.push(attr_str("gen_ai.operation.name", op));
            if span.agent {
                attrs.push(attr_str("gen_ai.agent.name", &span.title));
            }
            attrs.push(attr_str(
                "gen_ai.provider.name",
                provider_name(span.provider),
            ));
            attrs.push(attr_str("gen_ai.request.model", model));
            if let Some(u) = &span.usage {
                attrs.push(attr_int("gen_ai.usage.input_tokens", u.prompt()));
                attrs.push(attr_int("gen_ai.usage.output_tokens", u.output));
                if u.cache_read > 0 {
                    attrs.push(attr_int(
                        "gen_ai.usage.cache_read.input_tokens",
                        u.cache_read,
                    ));
                }
            }
            if span.agent {
                format!("invoke_agent {}", span.title)
            } else {
                format!("chat {model}")
            }
        }
        None => format!("node {}", span.mode),
    };
    if span.error.is_some() {
        attrs.push(attr_str("error.type", "node_failed"));
    }
    // An agent runs here, in this process; a model call goes out to the provider.
    let kind = if span.agent || span.model.is_none() {
        KIND_INTERNAL
    } else {
        KIND_CLIENT
    };
    body_of(span_json(
        &span.trace_id,
        &span.span_id,
        span.parent.as_deref(),
        name,
        kind,
        (start, end),
        attrs,
        span.error.as_deref(),
    ))
}

/// Sends the span in the background (errors are dropped: telemetry must not break runs).
/// `headers`: the exporter's own (see `parse_headers`).
pub fn export(endpoint: &str, headers: &str, span: NodeSpan) {
    let endpoint = endpoint.trim().to_string();
    if endpoint.is_empty() {
        return;
    }
    send(&endpoint, headers, otlp_body(&span));
}

/// The exporter's headers from `key=value` pairs split by commas or lines (the format of
/// OTEL_EXPORTER_OTLP_HEADERS). A pair without a name, with a name that is not a header
/// token, or with a line break in it is left out.
pub(crate) fn parse_headers(spec: &str) -> Vec<(String, String)> {
    spec.split([',', '\n', '\r'])
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let (name, value) = (name.trim(), value.trim());
            let token = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            (token && !value.is_empty()).then(|| (name.to_string(), value.to_string()))
        })
        .collect()
}

/// Spans waiting for the exporter; more are dropped (a trace is not worth the memory).
const EXPORT_QUEUE: usize = 256;

/// Sends an export body in the background, on one exporter thread. A thread per span piled
/// up without limit while a collector was slow (5 s each), an agent run making many spans.
/// `headers`: the exporter's own, `key=value` pairs (see `parse_headers`) — a hosted
/// collector's auth.
pub fn send(endpoint: &str, headers: &str, body: serde_json::Value) {
    type Item = (String, Vec<(String, String)>, serde_json::Value);
    type Queue = std::sync::mpsc::SyncSender<Item>;
    static EXPORTER: std::sync::LazyLock<Option<Queue>> = std::sync::LazyLock::new(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Item>(EXPORT_QUEUE);
        std::thread::Builder::new()
            .name("otel-export".to_string())
            .spawn(move || {
                for (endpoint, headers, body) in rx {
                    // The headers can carry a key: not taken along to another host.
                    if let Ok(client) = crate::http::api_client(Duration::from_secs(5)) {
                        let mut req = client.post(&endpoint).json(&body);
                        for (name, value) in &headers {
                            req = req.header(name.as_str(), value.as_str());
                        }
                        let _ = req.send();
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    let endpoint = endpoint.trim().to_string();
    if endpoint.is_empty() {
        return;
    }
    if let Some(queue) = EXPORTER.as_ref() {
        let _ = queue.try_send((endpoint, parse_headers(headers), body));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn spans_follow_the_genai_conventions() {
        let span = NodeSpan {
            trace_id: random_hex(16),
            span_id: random_hex(8),
            parent: None,
            agent: false,
            node_id: 7,
            title: "요약".to_string(),
            mode: "summarize",
            model: Some("claude-opus-5-5".to_string()),
            provider: Provider::Claude,
            usage: Some(Usage {
                input: 100,
                cache_read: 20,
                output: 30,
                ..Default::default()
            }),
            elapsed: Duration::from_millis(1500),
            error: None,
            skills: vec!["brief@abc123".to_string()],
        };
        assert_eq!(span.trace_id.len(), 32);
        let body = otlp_body(&span);
        let s = &body["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(s["name"], "chat claude-opus-5-5");
        assert_eq!(s["spanId"].as_str().unwrap().len(), 16);
        let attr = |k: &str| {
            s["attributes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["key"] == k)
                .map(|a| a["value"].clone())
        };
        assert_eq!(
            attr("gen_ai.provider.name").unwrap()["stringValue"],
            "anthropic"
        );
        assert_eq!(
            attr("gen_ai.usage.input_tokens").unwrap()["intValue"],
            "120"
        );
        assert_eq!(
            attr("gen_ai.usage.output_tokens").unwrap()["intValue"],
            "30"
        );
        let start: u128 = s["startTimeUnixNano"].as_str().unwrap().parse().unwrap();
        let end: u128 = s["endTimeUnixNano"].as_str().unwrap().parse().unwrap();
        assert_eq!(end - start, 1_500_000_000);
        assert_eq!(s["status"]["code"], 1);
        assert_eq!(
            attr("symphony.skills").unwrap()["stringValue"],
            "brief@abc123"
        );
        let failed = otlp_body(&NodeSpan {
            model: None,
            error: Some("시간 초과".to_string()),
            ..span
        });
        let f = &failed["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(f["name"], "node summarize");
        assert_eq!(f["status"]["code"], 2);
        assert!(!f.to_string().contains("gen_ai.request.model"));
        assert_eq!(f["kind"], 1, "work done here is internal");
        assert_eq!(s["kind"], 3, "a model call is a client span");
    }

    /// X6: an agent node is `invoke_agent` under the run span; its tool calls are
    /// `execute_tool <tool>` children of it, with arguments only when allowed.
    #[test]
    fn agent_and_tool_spans_hang_under_their_parents() {
        let agent = otlp_body(&NodeSpan {
            trace_id: "t".repeat(32),
            span_id: "a".repeat(16),
            parent: Some("r".repeat(16)),
            agent: true,
            node_id: 3,
            title: "조사".to_string(),
            mode: "agent",
            model: Some("m".to_string()),
            provider: Provider::Claude,
            usage: None,
            elapsed: Duration::from_millis(10),
            error: None,
            skills: Vec::new(),
        });
        let a = &agent["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(a["name"], "invoke_agent 조사");
        assert_eq!(a["parentSpanId"], "r".repeat(16));
        assert_eq!(a["kind"], 1);
        assert!(a.to_string().contains("\"invoke_agent\""));

        struct Fake;
        impl crate::agent::ToolBackend for Fake {
            fn catalog(&self) -> Vec<crate::agent::AgentTool> {
                Vec::new()
            }
            fn call(
                &self,
                _: &str,
                tool: &str,
                _: serde_json::Value,
                _: Duration,
            ) -> Result<String, String> {
                if tool == "bad" {
                    Err("no such file".to_string())
                } else {
                    Ok("found 3".to_string())
                }
            }
        }
        let (url, got) = collector();
        for content in [false, true] {
            let traced = TracedTools {
                inner: &Fake,
                endpoint: url.clone(),
                headers: String::new(),
                trace_id: "t".repeat(32),
                parent: "a".repeat(16),
                content,
            };
            use crate::agent::ToolBackend as _;
            assert_eq!(
                traced
                    .call(
                        "fs",
                        "search",
                        serde_json::json!({"q": "secret"}),
                        Duration::from_secs(1)
                    )
                    .unwrap(),
                "found 3"
            );
            assert!(
                traced
                    .call("fs", "bad", serde_json::json!({}), Duration::from_secs(1))
                    .is_err()
            );
        }
        let spans: Vec<serde_json::Value> = (0..4)
            .map(|_| {
                let b = got
                    .recv_timeout(Duration::from_secs(10))
                    .expect("span sent");
                b["resourceSpans"][0]["scopeSpans"][0]["spans"][0].clone()
            })
            .collect();
        let named = |n: &str, with: bool| {
            spans
                .iter()
                .find(|s| s["name"] == n && s.to_string().contains("secret") == with)
                .unwrap_or_else(|| panic!("{n} {with}: {spans:?}"))
                .clone()
        };
        let plain = named("execute_tool search", false);
        assert_eq!(plain["parentSpanId"], "a".repeat(16));
        assert_eq!(plain["traceId"], "t".repeat(32));
        assert_eq!(plain["status"]["code"], 1);
        let shown = named("execute_tool search", true);
        assert!(shown.to_string().contains("found 3"));
        let failed = spans
            .iter()
            .find(|s| s["name"] == "execute_tool bad")
            .unwrap();
        assert_eq!(failed["status"]["code"], 2);

        let run = run_body(&RunSpan {
            trace_id: "t".repeat(32),
            span_id: "r".repeat(16),
            start_ns: now_ns() - 1_000,
            run_id: "run-1".to_string(),
            scope: "all".to_string(),
            nodes: 3,
            failed: 1,
            stopped: None,
        });
        let r = &run["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(r["name"], format!("invoke_agent {RUN_AGENT}"));
        assert!(r.get("parentSpanId").is_none());
        assert_eq!(r["status"]["code"], 2, "a failed node marks the run");
    }

    /// The exporter sends the configured auth headers (`key=value,key=value`, as
    /// OTEL_EXPORTER_OTLP_HEADERS, or one per line); malformed pairs are left out.
    #[test]
    fn the_exporter_sends_its_auth_headers() {
        use std::io::{Read as _, Write as _};
        assert_eq!(
            parse_headers("authorization=Bearer K1, x-scope = team ,bad,=v,x\r\ny=1,a b=c"),
            vec![
                ("authorization".to_string(), "Bearer K1".to_string()),
                ("x-scope".to_string(), "team".to_string()),
                ("y".to_string(), "1".to_string()),
            ]
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/traces", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut s, _)) = listener.accept() else {
                return;
            };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                data.extend_from_slice(&buf[..n]);
                if n == 0 || String::from_utf8_lossy(&data).contains("\r\n\r\n") {
                    break;
                }
            }
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
            let _ = tx.send(String::from_utf8_lossy(&data).to_ascii_lowercase());
        });
        send(&url, "authorization=Bearer OTEL-K1", serde_json::json!({}));
        let head = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(head.contains("authorization: bearer otel-k1"), "{head}");
    }

    /// A local OTLP collector: hands over each posted body.
    pub(crate) fn collector() -> (String, std::sync::mpsc::Receiver<serde_json::Value>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/traces", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut data = Vec::new();
                let mut buf = [0u8; 8192];
                // Headers, then content-length bytes of body.
                let body = loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break None;
                    }
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).to_string();
                    if let Some(at) = text.find("\r\n\r\n") {
                        let len = text[..at]
                            .lines()
                            .find_map(|l| {
                                let l = l.to_ascii_lowercase();
                                l.strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if data.len() >= at + 4 + len {
                            break Some(data[at + 4..at + 4 + len].to_vec());
                        }
                    }
                };
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
                );
                if let Some(b) = body
                    && let Ok(v) = serde_json::from_slice(&b)
                {
                    let _ = tx.send(v);
                }
            }
        });
        (url, rx)
    }

    /// 2026-12-22, N8: with contents off, a failed tool's words stay on this PC too.
    #[test]
    fn a_tools_error_goes_out_only_with_contents_on() {
        let span = |content: Option<(String, String)>| ToolSpan {
            trace_id: random_hex(16),
            parent: random_hex(8),
            server: "s".into(),
            tool: "t".into(),
            start_ns: 1,
            end_ns: 2,
            error: Some("고객 번호 7788이 없습니다".into()),
            content,
        };
        let off = tool_body(&span(None)).to_string();
        // With the word before it: the random ids in a span can hold the digits.
        let words = "번호 7788";
        assert!(!off.contains(words) && off.contains("tool_error"), "{off}");
        let on = tool_body(&span(Some(("{}".into(), "x".into())))).to_string();
        assert!(on.contains(words), "{on}");
    }
}
