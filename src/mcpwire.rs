//! Wire rules of MCP 2026-07-28 (stateless) that the client (`mcp.rs`) and the canvas server
//! (`mcpserve.rs`) share: the `_meta` every request carries instead of an `initialize`
//! handshake, HTTP header values (plain, or `=?base64?…?=` when they cannot be sent as they
//! are), and the tool arguments a schema marks with `x-mcp-header`, mirrored into
//! `Mcp-Param-{Name}` headers.

use serde_json::Value;

/// The stateless revision.
pub const MODERN: &str = "2026-07-28";

pub const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";
pub const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// JSON-RPC error: the request's protocol version is not served (`data.supported`).
pub const UNSUPPORTED_VERSION: i64 = -32022;
/// JSON-RPC error: an HTTP header does not match the body.
pub const HEADER_MISMATCH: i64 = -32020;

/// The MCP Tasks extension (long tool calls answered with a task to poll).
pub const TASKS_EXTENSION: &str = "io.modelcontextprotocol/tasks";

/// Methods whose result names one thing, sent again in `Mcp-Name`.
const NAMED: &[&str] = &["tools/call", "resources/read", "prompts/get"];

/// Largest integer a header parameter may carry (JSON's safe integers).
const SAFE_INT: i64 = (1 << 53) - 1;

/// `params` with this client's `_meta` added (version, capabilities, identity).
pub fn with_meta(params: Value) -> Value {
    let mut params = match params {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    let meta = params
        .entry("_meta")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if let Value::Object(meta) = meta {
        meta.insert(META_VERSION.into(), Value::from(MODERN));
        // Questions (form or a page to open) and long tool calls as tasks.
        meta.insert(
            META_CAPS.into(),
            serde_json::json!({
                "elicitation": {"form": {}, "url": {}},
                "extensions": {TASKS_EXTENSION: {}},
            }),
        );
        meta.insert(
            META_CLIENT.into(),
            serde_json::json!({"name": "symphony-canvas", "version": env!("CARGO_PKG_VERSION")}),
        );
    }
    Value::Object(params)
}

/// The protocol version a request states in its `_meta` (none: a request of the
/// `initialize` era).
pub fn requested_version(msg: &Value) -> Option<&str> {
    msg["params"]["_meta"][META_VERSION].as_str()
}

/// What `Mcp-Name` carries for `method`: the tool or prompt name, or the resource URI.
pub fn name_of(method: &str, params: &Value) -> Option<String> {
    // The task methods name their task.
    if matches!(method, "tasks/get" | "tasks/update" | "tasks/cancel") {
        return params["taskId"].as_str().map(str::to_string);
    }
    if !NAMED.contains(&method) {
        return None;
    }
    let key = if method == "resources/read" {
        "uri"
    } else {
        "name"
    };
    params[key].as_str().map(str::to_string)
}

/// A header value: as it is when it is plain visible ASCII, otherwise the base64 form
/// (also for text that already looks like that form, so it is never decoded by mistake).
pub fn header_value(text: &str) -> String {
    let plain = !text.is_empty()
        && text.bytes().all(|b| (0x20..0x7f).contains(&b))
        && text.trim() == text
        && !looks_encoded(text);
    if plain || text.is_empty() {
        text.to_string()
    } else {
        format!("=?base64?{}?=", crate::llm::base64(text.as_bytes()))
    }
}

fn looks_encoded(text: &str) -> bool {
    text.starts_with("=?base64?") && text.ends_with("?=")
}

/// The text a header value stands for (the base64 form decoded). None: broken base64.
pub fn header_text(value: &str) -> Option<String> {
    let value = value.trim();
    if !looks_encoded(value) || value.len() < "=?base64??=".len() {
        return Some(value.to_string());
    }
    let inner = &value["=?base64?".len()..value.len() - 2];
    String::from_utf8(decode_base64(inner)?).ok()
}

pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// An HTTP token (RFC 9110 `tchar`s).
fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// The arguments a tool schema mirrors into headers: (property path, header name). Err for
/// a definition the client must leave out: a bad or repeated name, a type other than string,
/// integer or boolean, or a mark reached through anything but `properties`.
pub fn header_params(schema: &Value) -> Result<Vec<(Vec<String>, String)>, String> {
    fn walk(
        node: &Value,
        path: &mut Vec<String>,
        out: &mut Vec<(Vec<String>, String)>,
    ) -> Result<(), String> {
        let Some(props) = node.get("properties").and_then(Value::as_object) else {
            return Ok(());
        };
        for (key, sub) in props {
            path.push(key.clone());
            if let Some(mark) = sub.get("x-mcp-header") {
                let name = mark.as_str().unwrap_or("");
                if !is_token(name) {
                    return Err(format!("'{key}': header name '{name}' is not a token"));
                }
                let kind = sub["type"].as_str().unwrap_or("");
                if !matches!(kind, "string" | "integer" | "boolean") {
                    return Err(format!("'{key}': a header carries no '{kind}'"));
                }
                if out.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
                    return Err(format!("header '{name}' appears twice"));
                }
                out.push((path.clone(), name.to_string()));
            }
            walk(sub, path, out)?;
            path.pop();
        }
        Ok(())
    }
    fn count_marks(node: &Value) -> usize {
        match node {
            Value::Object(map) => {
                usize::from(map.contains_key("x-mcp-header"))
                    + map.values().map(count_marks).sum::<usize>()
            }
            Value::Array(items) => items.iter().map(count_marks).sum(),
            _ => 0,
        }
    }
    let mut out = Vec::new();
    walk(schema, &mut Vec::new(), &mut out)?;
    // A mark under items, oneOf, $ref … is not reached through properties alone.
    if count_marks(schema) != out.len() {
        return Err("x-mcp-header outside a chain of properties".to_string());
    }
    Ok(out)
}

/// `Mcp-Param-{Name}` headers for a call with `args`. A missing or null argument sends no
/// header.
pub fn param_headers(schema: &Value, args: &Value) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (path, name) in header_params(schema)? {
        let mut value = args;
        for key in &path {
            value = &value[key.as_str()];
        }
        let text = match value {
            Value::Null => continue,
            Value::Bool(b) => b.to_string(),
            Value::String(s) => header_value(s),
            Value::Number(n) => match n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|f| f.fract() == 0.0 && f.abs() <= SAFE_INT as f64)
                    .map(|f| f as i64)
            }) {
                // `unsigned_abs`: i64::MIN has no `abs` (a panic in debug, itself in release).
                Some(i) if i.unsigned_abs() <= SAFE_INT.unsigned_abs() => i.to_string(),
                _ => return Err(format!("'{}' is not a header integer", path.join("."))),
            },
            _ => return Err(format!("'{}' cannot go in a header", path.join("."))),
        };
        out.push((format!("Mcp-Param-{name}"), text));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_goes_into_the_params() {
        let p = with_meta(serde_json::json!({"name": "t"}));
        assert_eq!(p["name"], "t");
        assert_eq!(p["_meta"][META_VERSION], MODERN);
        // Asked by form or page, and long calls as tasks; nothing else (no sampling, roots).
        assert_eq!(
            p["_meta"][META_CAPS],
            serde_json::json!({"elicitation": {"form": {}, "url": {}}, "extensions": {TASKS_EXTENSION: {}}})
        );
        assert_eq!(p["_meta"][META_CLIENT]["name"], "symphony-canvas");
        assert_eq!(
            requested_version(&serde_json::json!({"params": p})),
            Some(MODERN)
        );
        assert_eq!(with_meta(Value::Null)["_meta"][META_VERSION], MODERN);
    }

    #[test]
    fn header_values_round_trip() {
        assert_eq!(header_value("get_weather"), "get_weather");
        for odd in ["안녕", " lead", "trail ", "a\nb", "=?base64?abc?="] {
            let v = header_value(odd);
            assert!(v.starts_with("=?base64?"), "{odd} -> {v}");
            assert!(v.bytes().all(|b| (0x20..0x7f).contains(&b)));
            assert_eq!(header_text(&v).as_deref(), Some(odd));
        }
        assert_eq!(
            header_value("Hello, 世界"),
            "=?base64?SGVsbG8sIOS4lueVjA==?="
        );
        assert_eq!(header_text("=?base64?***?="), None);
        assert_eq!(header_text("plain").as_deref(), Some("plain"));
    }

    #[test]
    fn names_come_from_the_body() {
        let p = serde_json::json!({"name": "t", "uri": "file:///a"});
        assert_eq!(name_of("tools/call", &p).as_deref(), Some("t"));
        assert_eq!(name_of("resources/read", &p).as_deref(), Some("file:///a"));
        assert_eq!(name_of("tools/list", &p), None);
    }

    #[test]
    fn marked_arguments_become_headers() {
        let schema = serde_json::json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "n": {"type": "integer", "x-mcp-header": "Count"},
            "on": {"type": "boolean", "x-mcp-header": "On"},
            "deep": {"type": "object", "properties": {
                "id": {"type": "string", "x-mcp-header": "Id"}}},
            "plain": {"type": "string"},
        }});
        let args = serde_json::json!({"region": "서울", "n": 42.0, "on": true,
            "deep": {"id": "x"}, "plain": "p"});
        let mut got = param_headers(&schema, &args).unwrap();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("Mcp-Param-Count".to_string(), "42".to_string()),
                ("Mcp-Param-Id".to_string(), "x".to_string()),
                ("Mcp-Param-On".to_string(), "true".to_string()),
                ("Mcp-Param-Region".to_string(), header_value("서울")),
            ]
        );
        // Missing or null: no header.
        let none = param_headers(&schema, &serde_json::json!({"region": null})).unwrap();
        assert!(none.is_empty());
        assert!(param_headers(&schema, &serde_json::json!({"n": 1.5})).is_err());
    }

    #[test]
    fn bad_marks_make_the_tool_invalid() {
        let bad = [
            serde_json::json!({"properties": {"a": {"type": "number", "x-mcp-header": "A"}}}),
            serde_json::json!({"properties": {"a": {"type": "string", "x-mcp-header": "A B"}}}),
            serde_json::json!({"properties": {"a": {"type": "string", "x-mcp-header": ""}}}),
            serde_json::json!({"properties": {
                "a": {"type": "string", "x-mcp-header": "Dup"},
                "b": {"type": "string", "x-mcp-header": "dup"}}}),
            serde_json::json!({"properties": {"a": {"type": "array",
                "items": {"type": "string", "x-mcp-header": "A"}}}}),
            serde_json::json!({"properties": {"a": {"oneOf": [
                {"type": "string", "x-mcp-header": "A"}]}}}),
        ];
        for schema in bad {
            assert!(header_params(&schema).is_err(), "{schema}");
        }
        assert_eq!(header_params(&serde_json::json!({})).unwrap(), Vec::new());
    }

    /// The smallest i64 has no absolute value: it is refused, not wrapped past the check
    /// (release builds) or a panic (debug).
    #[test]
    fn the_smallest_integer_is_not_a_header_integer() {
        let schema = serde_json::json!({"type": "object", "properties": {
            "n": {"type": "integer", "x-mcp-header": "N"}}});
        let args = serde_json::json!({"n": i64::MIN});
        assert!(param_headers(&schema, &args).is_err());
        let ok = serde_json::json!({"n": -5});
        assert_eq!(
            param_headers(&schema, &ok).unwrap(),
            vec![("Mcp-Param-N".to_string(), "-5".to_string())]
        );
    }
}
