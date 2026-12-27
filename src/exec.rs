//! What the data and flow modes do, apart from the UI and the job plumbing: building
//! schemas, filling templates, matching patterns, splitting lists, judging verdicts.
//! Everything here is plain functions on text so it can be tested without a window.

use serde_json::{Value, json};

// ── JSON extraction ─────────────────────────────────────────────

/// JSON Schema for an extraction spec. The spec is either a JSON Schema itself (starts with
/// `{`) or one field per line: `name: what it is`, optionally typed as
/// `name (number|integer|boolean|list): what it is`; `items[].name` is a field of each item
/// of a list. Every field is required and nothing else is allowed, which is what Claude's
/// and Gemini's schema modes expect.
pub fn field_schema(spec: &str) -> Result<Value, String> {
    let spec = spec.trim();
    if spec.starts_with(['{', '[']) {
        let schema: Value = serde_json::from_str(spec)
            .map_err(|e| format!("JSON 스키마를 읽지 못했습니다: {e}"))?;
        if !schema.is_object() {
            return Err("JSON 스키마는 객체여야 합니다".to_string());
        }
        return Ok(schema);
    }
    let mut fields = ClosedObject::new();
    for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (head, desc) = match line.split_once(':') {
            Some((h, d)) => (h.trim(), d.trim()),
            None => (line, ""),
        };
        let (name, kind) = match head.split_once('(') {
            Some((n, rest)) => (n.trim(), rest.trim_end_matches(')').trim().to_lowercase()),
            None => (head, String::new()),
        };
        if name.is_empty() {
            continue;
        }
        let mut field = match kind.as_str() {
            "number" | "숫자" => json!({"type": "number"}),
            "integer" | "int" | "정수" => json!({"type": "integer"}),
            "boolean" | "bool" | "참거짓" => json!({"type": "boolean"}),
            "list" | "array" | "목록" => json!({"type": "array", "items": {"type": "string"}}),
            "" | "string" | "text" | "글" => json!({"type": "string"}),
            other => {
                return Err(format!(
                    "알 수 없는 필드 형식 '{other}' (number·integer·boolean·list)"
                ));
            }
        };
        if !desc.is_empty() {
            field["description"] = Value::String(desc.to_string());
        }
        match name.split_once("[].") {
            Some((list, item)) if !list.trim().is_empty() && !item.trim().is_empty() => {
                fields.put_in_items(list.trim(), item.trim(), field);
            }
            _ => fields.put(name, field),
        }
    }
    let schema = fields.done();
    if schema["required"] == json!([]) {
        return Err("추출할 필드를 한 줄에 하나씩 쓰세요 (예: 회사명: 계약 상대 회사)".to_string());
    }
    Ok(schema)
}

/// An object with these fields, all of them and no other, in the order they are put in.
pub(crate) struct ClosedObject(Value);

impl ClosedObject {
    pub(crate) fn new() -> Self {
        Self(json!({
            "type": "object",
            "properties": {},
            "required": [],
            "additionalProperties": false,
        }))
    }

    pub(crate) fn put(&mut self, name: &str, field: Value) {
        if self.0["properties"].get(name).is_none()
            && let Some(required) = self.0["required"].as_array_mut()
        {
            required.push(Value::String(name.to_string()));
        }
        self.0["properties"][name] = field;
    }

    /// Puts `field` in the items of the list `list`, which is a list of objects then.
    pub(crate) fn put_in_items(&mut self, list: &str, item: &str, field: Value) {
        let had = self.0["properties"]
            .get(list)
            .map_or(&Value::Null, |l| &l["items"]);
        let mut items = if had["properties"].is_object() {
            Self(had.clone())
        } else {
            Self::new()
        };
        items.put(item, field);
        self.put(list, json!({"type": "array", "items": items.0}));
    }

    pub(crate) fn done(self) -> Value {
        self.0
    }
}

/// The instruction an extraction node sends with its spec.
pub fn extract_prompt(spec: &str) -> String {
    format!(
        "Extract the fields below from the reference data you were given. Use only what the \
         data says; when a field is not there, use an empty value (\"\", 0, false or []).\n\
         Fields:\n{}",
        spec.trim()
    )
}

/// The JSON object in a model answer, pretty-printed. Tolerates code fences and prose
/// around it (providers that cannot enforce a schema sometimes add them).
pub fn json_answer(text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    let candidate = match (trimmed.find('{'), trimmed.rfind('}')) {
        (Some(a), Some(b)) if b > a => &trimmed[a..=b],
        _ => return Err("답에 JSON 객체가 없습니다".to_string()),
    };
    let value: Value =
        serde_json::from_str(candidate).map_err(|e| format!("답의 JSON을 읽지 못했습니다: {e}"))?;
    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
}

// ── Inputs ──────────────────────────────────────────────────────

/// One upstream output a data node works on.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDoc {
    pub title: String,
    pub text: String,
}

/// All inputs as one text, in link order.
pub fn joined(inputs: &[InputDoc]) -> String {
    inputs
        .iter()
        .map(|i| i.text.trim_end())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The input a placeholder name points at: a 1-based link number or a title.
fn input_named<'a>(inputs: &'a [InputDoc], name: &str) -> Option<&'a InputDoc> {
    match name.parse::<usize>() {
        Ok(n) if n >= 1 => inputs.get(n - 1),
        _ => inputs.iter().find(|i| i.title == name),
    }
}

// ── Template ────────────────────────────────────────────────────

/// Fills `{{…}}` placeholders from the inputs:
/// `{{input}}` all inputs, `{{1}}` the first link, `{{제목}}` the input with that title,
/// `{{1.field}}` / `{{제목.a.b}}` a field of an input that is a JSON object (lists become
/// one item per line). Every unknown name is reported, not left in the text.
#[cfg(test)]
pub fn render_template(template: &str, inputs: &[InputDoc]) -> Result<String, String> {
    render_template_vars(template, inputs, &[])
}

/// `render_template` that fills the run variables too, in the same pass: a value holding
/// `{{1}}` is those words, not the first input (12-22, R12).
pub fn render_template_vars(
    template: &str,
    inputs: &[InputDoc],
    vars: &[crate::store::RunVar],
) -> Result<String, String> {
    render_with_vars(template, inputs, vars, &|s: &str| s.to_string())
}

/// `render_template_vars` with every filled-in value passed through `escape` (the
/// template's own text is kept as written).
fn render_with_vars(
    template: &str,
    inputs: &[InputDoc],
    vars: &[crate::store::RunVar],
    escape: &dyn Fn(&str) -> String,
) -> Result<String, String> {
    render_vars_apart(template, inputs, vars, escape, escape)
}

/// `render_with_vars` with the run variables escaped by `var_escape`.
fn render_vars_apart(
    template: &str,
    inputs: &[InputDoc],
    vars: &[crate::store::RunVar],
    escape: &dyn Fn(&str) -> String,
    var_escape: &dyn Fn(&str) -> String,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = template;
    let mut unknown: Vec<String> = Vec::new();
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = after[..end].trim();
        let var = name
            .strip_prefix("var.")
            .and_then(|v| vars.iter().find(|r| r.name.trim() == v.trim()));
        match var
            .map(|r| Ok(var_escape(&r.value)))
            .unwrap_or_else(|| placeholder(name, inputs).map(|text| escape(&text)))
        {
            Ok(text) => out.push_str(&text),
            Err(()) => unknown.push(name.to_string()),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if unknown.is_empty() {
        Ok(out)
    } else {
        let names: Vec<String> = inputs
            .iter()
            .enumerate()
            .map(|(i, d)| format!("{}={}", i + 1, d.title))
            .collect();
        Err(format!(
            "모르는 자리표시자: {} (입력: {})",
            unknown
                .iter()
                .map(|u| format!("{{{{{u}}}}}"))
                .collect::<Vec<_>>()
                .join(", "),
            if names.is_empty() {
                "없음".to_string()
            } else {
                names.join(", ")
            }
        ))
    }
}

/// Whether `text` says where its inputs go (`{{1}}`, `{{input}}`, a title).
pub fn names_inputs(text: &str) -> bool {
    text.split("{{").skip(1).any(|rest| {
        rest.split_once("}}")
            .is_some_and(|(name, _)| !name.trim_start().starts_with("var."))
    })
}

fn placeholder(name: &str, inputs: &[InputDoc]) -> Result<String, ()> {
    if name == "input" || name == "입력" {
        return Ok(joined(inputs));
    }
    if let Some(doc) = input_named(inputs, name) {
        return Ok(doc.text.trim_end().to_string());
    }
    // `{{title.field.sub}}`: the longest title prefix that names an input wins, so titles
    // may contain dots themselves.
    let parts: Vec<&str> = name.split('.').collect();
    for cut in (1..parts.len()).rev() {
        let head = parts[..cut].join(".");
        if let Some(doc) = input_named(inputs, &head) {
            let value = json_value(&doc.text).ok_or(())?;
            let mut cur = &value;
            for key in &parts[cut..] {
                cur = match cur {
                    Value::Object(map) => map.get(*key).ok_or(())?,
                    Value::Array(items) => {
                        items.get(key.parse::<usize>().map_err(|_| ())?).ok_or(())?
                    }
                    _ => return Err(()),
                };
            }
            return Ok(value_text(cur));
        }
    }
    Err(())
}

/// The JSON object or array in a text (code fences and prose around it allowed).
pub fn json_value(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let a = t.find(['{', '['])?;
    let close = if t[a..].starts_with('{') { '}' } else { ']' };
    let b = t.rfind(close)?;
    (b > a)
        .then(|| serde_json::from_str(&t[a..=b]).ok())
        .flatten()
}

/// A JSON value as text: strings bare, lists one item per line, objects as JSON.
pub fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(items) => items.iter().map(value_text).collect::<Vec<_>>().join("\n"),
        Value::Object(_) => serde_json::to_string_pretty(v).unwrap_or_default(),
        other => other.to_string(),
    }
}

// ── Merge ───────────────────────────────────────────────────────

/// Inputs one after another under their titles. A non-empty `heading` goes on top.
pub fn merge(heading: &str, inputs: &[InputDoc]) -> String {
    let mut parts = Vec::new();
    if !heading.trim().is_empty() {
        parts.push(heading.trim().to_string());
    }
    for doc in inputs.iter().filter(|d| !d.text.trim().is_empty()) {
        parts.push(format!("## {}\n{}", doc.title, doc.text.trim_end()));
    }
    parts.join("\n\n")
}

// ── Regex ───────────────────────────────────────────────────────

/// Line 1 is a pattern. With a second line `=> replacement` every match is replaced
/// (`$1`, `${name}` refer to groups); without it the matches are listed one per line
/// (group 1 when the pattern has one, else the whole match).
pub fn regex_apply(spec: &str, text: &str) -> Result<String, String> {
    let mut lines = spec.lines();
    let pattern = lines.next().unwrap_or("").trim();
    if pattern.is_empty() {
        return Err("첫 줄에 정규식을 쓰세요".to_string());
    }
    let re = regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| format!("정규식 오류: {e}"))?;
    let replacement = lines
        .map(str::trim_start)
        .find_map(|l| l.strip_prefix("=>"))
        .map(|r| r.strip_prefix(' ').unwrap_or(r));
    if let Some(rep) = replacement {
        return Ok(re.replace_all(text, rep).into_owned());
    }
    let found: Vec<String> = re
        .captures_iter(text)
        .filter_map(|c| {
            c.get(1)
                .or_else(|| c.get(0))
                .map(|m| m.as_str().to_string())
        })
        .collect();
    if found.is_empty() {
        return Err("일치하는 부분이 없습니다".to_string());
    }
    Ok(found.join("\n"))
}

// ── Wait ────────────────────────────────────────────────────────

/// How long a wait node waits: `90` or `90s`, `5m`, `2h`, or a clock time `14:30` (today, or
/// tomorrow once it has passed). At most a day.
pub fn wait_duration(
    spec: &str,
    now: chrono::DateTime<chrono::Local>,
) -> Result<std::time::Duration, String> {
    use chrono::{NaiveTime, TimeZone};
    let s = spec.trim().to_lowercase();
    let secs: i64 = if matches!(s.as_str(), "할인" | "offpeak" | "off-peak") {
        (crate::schedule::deepseek_offpeak_from(now) - now).num_seconds()
    } else if let Ok(t) = NaiveTime::parse_from_str(&s, "%H:%M") {
        secs_until_clock(now.naive_local(), now.timestamp(), t, |w| {
            chrono::Local
                .from_local_datetime(&w)
                .earliest()
                .map(|at| at.timestamp())
        })?
    } else {
        let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
        let n: i64 = num
            .parse()
            .map_err(|_| "대기 시간을 읽지 못했습니다 (예: 90, 5m, 2h, 14:30)".to_string())?;
        match unit.trim() {
            "" | "s" | "초" => n,
            "m" | "분" => n.saturating_mul(60),
            "h" | "시간" => n.saturating_mul(3600),
            other => return Err(format!("모르는 단위 '{other}' (s·m·h)")),
        }
    };
    if !(0..=86_400).contains(&secs) {
        return Err("대기는 하루(24시간)까지입니다".to_string());
    }
    Ok(std::time::Duration::from_secs(secs as u64))
}

/// Seconds from `now` (its wall time and its instant) to the next `t` on the wall clock:
/// today's, or tomorrow's once today's has passed. `resolve` turns a wall time into an
/// instant (None in a gap the clocks skip).
pub(crate) fn secs_until_clock(
    now_wall: chrono::NaiveDateTime,
    now_ts: i64,
    t: chrono::NaiveTime,
    resolve: impl Fn(chrono::NaiveDateTime) -> Option<i64>,
) -> Result<i64, String> {
    let missing = || "그 시각을 이 시간대에서 찾을 수 없습니다".to_string();
    if let Some(today) = resolve(now_wall.date().and_time(t))
        && today > now_ts
    {
        return Ok(today - now_ts);
    }
    // Tomorrow's own wall time: today's instant plus 24 hours was an hour off across a
    // change to or from summer time.
    let tomorrow = now_wall.date().succ_opt().ok_or_else(missing)?;
    let at = resolve(tomorrow.and_time(t)).ok_or_else(missing)?;
    Ok(at - now_ts)
}

// ── Files ───────────────────────────────────────────────────────

/// Largest file a read node takes in (per file).
pub const FILE_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// `rel` inside `dir`, or why not: absolute paths, drive letters and `..` are refused, and
/// the resolved parent must still be inside `dir` (a link pointing out does not escape).
pub fn safe_path(dir: &std::path::Path, rel: &str) -> Result<std::path::PathBuf, String> {
    use std::path::Component;
    if dir.as_os_str().is_empty() {
        return Err("설정에서 파일 노드가 쓸 폴더를 먼저 고르세요".to_string());
    }
    let rel = rel.trim();
    if rel.is_empty() {
        return Err("파일 이름이 비어 있습니다".to_string());
    }
    // A canvas made on Windows writes folders with a backslash, which elsewhere is a letter
    // of the name.
    let rel = &if cfg!(windows) {
        rel.to_string()
    } else {
        rel.replace('\\', "/")
    };
    let rel_path = std::path::Path::new(rel);
    if !rel_path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "'{rel}': 폴더 안의 상대 경로만 쓸 수 있습니다 (.. 과 절대 경로 금지)"
        ));
    }
    // Windows writes "회의록 10:30.md" into a hidden stream of an empty file "회의록 10", with
    // no error (12-22, L3); the names below reach a device, or a file Explorer cannot open.
    if cfg!(windows)
        && rel_path
            .components()
            .any(|c| !name_fits_windows(c.as_os_str()))
    {
        return Err(format!(
            "'{rel}': 윈도우에서 파일 이름으로 쓸 수 없습니다 (: * ? \" < > | , 끝의 점, CON·NUL 같은 이름)"
        ));
    }
    let root = dir
        .canonicalize()
        .map_err(|e| format!("허용 폴더를 찾을 수 없습니다: {e}"))?;
    let full = root.join(rel_path);
    let parent = full.parent().unwrap_or(&root);
    let parent = parent
        .canonicalize()
        .map_err(|_| format!("'{rel}': 폴더가 없습니다"))?;
    if !parent.starts_with(&root) {
        return Err(format!("'{rel}': 허용 폴더 밖입니다"));
    }
    let file = parent.join(full.file_name().ok_or("파일 이름이 없습니다")?);
    if std::fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("'{rel}': 링크 파일은 읽거나 쓸 수 없습니다"));
    }
    Ok(file)
}

/// Whether Windows can hold a file or folder of this name as it is written.
fn name_fits_windows(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    let stem = name.split('.').next().unwrap_or("").trim_end();
    name == "."
        || !(name.contains([':', '*', '?', '"', '<', '>', '|'])
            || name.chars().any(|c| c < ' ')
            || name.ends_with(['.', ' '])
            || crate::sysout::is_device_name(stem))
}

/// Reads the files listed one per line (relative to `dir`); several come back under
/// `## name` headings.
pub fn read_files(dir: &std::path::Path, spec: &str) -> Result<String, String> {
    let names: Vec<&str> = spec
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if names.is_empty() {
        return Err("읽을 파일을 한 줄에 하나씩 쓰세요".to_string());
    }
    let mut parts = Vec::new();
    for name in &names {
        let path = safe_path(dir, name)?;
        let meta = std::fs::metadata(&path).map_err(|e| format!("'{name}': {e}"))?;
        if meta.len() > FILE_MAX_BYTES {
            return Err(format!("'{name}': 파일이 너무 큽니다 (2MB까지)"));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("'{name}': {e}"))?;
        let text =
            String::from_utf8(bytes).map_err(|_| format!("'{name}': UTF-8 글 파일이 아닙니다"))?;
        parts.push(if names.len() == 1 {
            text
        } else {
            format!("## {name}\n{}", text.trim_end())
        });
    }
    Ok(parts.join("\n\n"))
}

/// Writes `content` to `rel` inside `dir`. An existing file is never replaced: the new
/// one gets ` (2)`, ` (3)`, … before its extension. Returns the path written.
pub fn write_file(dir: &std::path::Path, rel: &str, content: &str) -> Result<String, String> {
    write_bytes(dir, rel, content.as_bytes())
}

/// `write_file` for any bytes (files a hosted skill made).
pub fn write_bytes(dir: &std::path::Path, rel: &str, content: &[u8]) -> Result<String, String> {
    write_new(&safe_path(dir, rel)?, content)
}

/// Writes a new file at `path`, numbering the name if it is taken.
pub fn write_new(path: &std::path::Path, content: &[u8]) -> Result<String, String> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    // `create_new` claims the name atomically: two nodes saving at once never share it.
    use std::io::Write as _;
    let mut target = path.to_path_buf();
    for n in 2..10_000 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut f) => {
                f.write_all(content)
                    .map_err(|e| format!("저장 실패: {e}"))?;
                return Ok(target.display().to_string());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                target = path.with_file_name(format!("{stem} ({n}){ext}"));
            }
            Err(e) => return Err(format!("저장 실패: {e}")),
        }
    }
    Err("같은 이름의 파일이 너무 많습니다".to_string())
}

// ── HTTP ────────────────────────────────────────────────────────

/// A request an HTTP node sends.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpSpec {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// `METHOD URL` (or just a URL for GET), header lines `Name: value`, a blank line, then
/// the body.
pub fn parse_http(spec: &str) -> Result<HttpSpec, String> {
    let mut lines = spec.lines();
    let first = lines
        .by_ref()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or("첫 줄에 요청을 쓰세요 (예: GET https://…)")?;
    let (method, url) = match first.split_once(char::is_whitespace) {
        Some((m, u)) if m.chars().all(|c| c.is_ascii_alphabetic()) => {
            (m.to_ascii_uppercase(), u.trim().to_string())
        }
        _ => ("GET".to_string(), first.to_string()),
    };
    if !matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"
    ) {
        return Err(format!("모르는 메서드 '{method}'"));
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("'{url}': http:// 또는 https:// 주소여야 합니다"));
    }
    let mut headers = Vec::new();
    let mut body = Vec::new();
    let mut in_body = false;
    for line in lines {
        if in_body {
            body.push(line);
        } else if line.trim().is_empty() {
            in_body = true;
        } else {
            let (k, v) = line.split_once(':').ok_or_else(|| {
                format!("'{line}': 헤더는 '이름: 값' 형식입니다 (본문 앞에는 빈 줄)")
            })?;
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    Ok(HttpSpec {
        method,
        url,
        headers,
        body: body.join("\n").trim().to_string(),
    })
}

/// Fills an HTTP node's spec: the request line and headers get values without line
/// breaks (an input must not add headers or start the body), and a JSON body gets
/// JSON-escaped values (quotes and newlines in an answer keep the body valid).
#[cfg(test)]
pub fn render_http(spec: &str, inputs: &[InputDoc]) -> Result<String, String> {
    render_http_vars(spec, inputs, &[])
}

/// `render_http` that fills the run variables too, escaped as inputs are: filled into the
/// spec before it, a value with a quote broke the JSON body and a newline added headers.
pub fn render_http_vars(
    spec: &str,
    inputs: &[InputDoc],
    vars: &[crate::store::RunVar],
) -> Result<String, String> {
    // As `parse_http` reads it: empty lines before the request are none, and a line of
    // spaces ends the headers too. The body after such a line was filled as headers are, and
    // a quote in an answer broke its JSON (12-27, B13).
    let spec = spec.trim_start();
    let mut at = 0;
    let gap = spec.split_inclusive('\n').find_map(|line| {
        let from = at;
        at += line.len();
        line.trim().is_empty().then_some((from, at))
    });
    let (head, body) = match gap {
        Some((end, from)) => (
            spec[..end].trim_end_matches(['\r', '\n']),
            Some(&spec[from..]),
        ),
        None => (spec, None),
    };
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");
    // The request line: a value in the address is percent-encoded (`&`, `#`, `+`, `/`
    // in an answer added parameters, cut the address or climbed the path). A placeholder
    // that starts the address is the address itself (a link from an input): kept whole.
    let (line, headers) = match head.split_once('\n') {
        Some((l, h)) => (l, Some(h)),
        None => (head, None),
    };
    let (method, url) = match line.trim_start().split_once(char::is_whitespace) {
        Some((m, u)) if m.chars().all(|c| c.is_ascii_alphabetic()) => {
            (&line[..line.len() - u.len()], u)
        }
        _ => ("", line),
    };
    let lead = url.trim_start();
    let (whole, rest) = match lead.strip_prefix("{{").and_then(|r| r.find("}}")) {
        Some(end) => lead.split_at(end + 4),
        None => ("", lead),
    };
    let mut out = method.to_string();
    out.push_str(&url[..url.len() - lead.len()]);
    out.push_str(&render_with_vars(whole, inputs, vars, &one_line)?);
    // A run variable is the person's own value (a caller's is shown for approval first):
    // it keeps its `/`, `?`, `&` and `=`, as specs written before 12-12 expect
    // (`{{var.path}}` = `v1/users`); only what cannot stand in an address is encoded.
    out.push_str(&render_vars_apart(
        rest,
        inputs,
        vars,
        &|s: &str| crate::media::url_encode(s),
        &url_keep_structure,
    )?);
    if let Some(headers) = headers {
        out.push('\n');
        out.push_str(&render_with_vars(headers, inputs, vars, &one_line)?);
    }
    if let Some(body) = body {
        let json = body.trim_start().starts_with(['{', '[']);
        let filled = if json {
            render_with_vars(body, inputs, vars, &|s: &str| {
                let quoted = serde_json::to_string(s).unwrap_or_default();
                quoted[1..quoted.len() - 1].to_string()
            })?
        } else {
            render_with_vars(body, inputs, vars, &|s: &str| s.to_string())?
        };
        out.push_str("\n\n");
        out.push_str(&filled);
    }
    Ok(out)
}

/// `s` for an address with its structure kept: letters, digits and every character an
/// address may hold as it is (`/ ? # & = : @ % +` and the like) stay; spaces, line breaks,
/// quotes, other characters outside ASCII and the rest are percent-encoded.
fn url_keep_structure(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Environment variables a spec may use: only these, so a node from an imported file or
/// a blueprint cannot read the provider keys out of the environment.
pub const ENV_PREFIX: &str = "SYMPHONY_";

/// The values of the `{{env:…}}` variables `spec` names that are set (and may be filled).
pub fn env_values(spec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = spec;
    while let Some(start) = rest.find("{{env:") {
        let after = &rest[start + 6..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let name = after[..end].trim();
        if name.starts_with(ENV_PREFIX)
            && let Ok(v) = std::env::var(name)
            && !v.is_empty()
        {
            out.push(v);
        }
        rest = &after[end + 2..];
    }
    out
}

/// Shortest value `mask_secrets` hides: a shorter one ("1", "on") would blank ordinary
/// words all over a message.
const SECRET_MIN: usize = 6;

/// `text` with every one of `secrets` replaced by `***` (longest first, so a key that
/// contains another is hidden whole).
pub fn mask_secrets(text: &str, secrets: &[String]) -> String {
    let mut sorted: Vec<&str> = secrets
        .iter()
        .map(|s| s.trim())
        .filter(|s| s.chars().count() >= SECRET_MIN)
        .collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_string();
    for s in sorted {
        if out.contains(s) {
            out = out.replace(s, "***");
        }
    }
    out
}

/// Fills `{{env:NAME}}` from the environment (NAME must start with `SYMPHONY_`). Runs on
/// the spec as written, before the inputs go in, so input text cannot ask for a variable.
pub fn fill_env(spec: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = spec;
    while let Some(start) = rest.find("{{env:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        let end = after.find("}}").ok_or("{{env:…}}가 닫히지 않았습니다")?;
        let name = after[..end].trim();
        if !name.starts_with(ENV_PREFIX) {
            return Err(format!(
                "환경 변수 '{name}'는 쓸 수 없습니다 — {ENV_PREFIX}로 시작하는 이름만 됩니다"
            ));
        }
        let value = std::env::var(name).map_err(|_| format!("환경 변수 {name}가 없습니다"))?;
        out.push_str(&value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

// ── Map ─────────────────────────────────────────────────────────

/// Most items one map node runs (each is a model call: a long list is a big bill).
pub const MAP_MAX_ITEMS: usize = 100;

/// The items in a map node's input: the elements of a JSON array, else the non-empty
/// lines with list markers (`- `, `* `, `• `, `1. `, `2) `) taken off. Markdown that only
/// shapes the text is not an item: headings (`## 질문`), rules, code fences and table rules
/// (each was a paid model call that answered a heading).
pub fn split_items(text: &str) -> Vec<String> {
    let t = text.trim();
    let list = |t: &str| match serde_json::from_str::<Value>(t) {
        Ok(Value::Array(items)) if t.starts_with('[') => Some(items),
        _ => None,
    };
    // Asked for JSON, an AI writes it in a code block as often as not: its lines were the
    // items, brackets and all (12-27, B7).
    if let Some(items) = list(t).or_else(|| list(only_block(t)?.trim())) {
        return items
            .iter()
            .map(|v| match v {
                Value::Object(_) | Value::Array(_) => v.to_string(),
                other => value_text(other),
            })
            .filter(|s| !s.trim().is_empty())
            .collect();
    }
    let marker = regex::Regex::new(r"^(?:[-*•]\s+|\d{1,3}[.)]\s+)").expect("static regex");
    let shape =
        regex::Regex::new(r"^(?:#{1,6}(?:\s|$)|(?:[-*_]\s*){3,}$|```|~~~)").expect("static regex");
    // `|---|:--:|`: pipes, dashes, colons and spaces only.
    let table_rule = |l: &str| {
        l.contains('|') && l.contains('-') && l.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
    };
    t.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !shape.is_match(l) && !table_rule(l))
        .map(|l| marker.replace(l, "").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// What is in the one code block of `text`; none when there are more.
fn only_block(text: &str) -> Option<&str> {
    let mut marks = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            marks.push((at, at + line.len()));
        }
        at += line.len();
    }
    match marks.as_slice() {
        [(_, from), (to, _)] => Some(&text[*from..*to]),
        _ => None,
    }
}

/// One item's prompt: `{{item}}` and `{{index}}` (1-based) filled; a template without
/// `{{item}}` gets the item after it.
pub fn item_prompt(template: &str, item: &str, index: usize) -> String {
    let filled = template.replace("{{index}}", &index.to_string());
    if filled.contains("{{item}}") {
        filled.replace("{{item}}", item)
    } else {
        format!("{}\n\n{item}", filled.trim_end())
    }
}

/// The map node's output: one numbered section per item, in input order.
pub fn map_output(items: &[String], results: &[Result<String, String>]) -> String {
    items
        .iter()
        .zip(results)
        .enumerate()
        .map(|(i, (item, r))| {
            let head: String = item.chars().take(60).collect();
            let more = if item.chars().count() > 60 { "…" } else { "" };
            let body = match r {
                Ok(text) => text.trim_end().to_string(),
                Err(e) => format!("{MAP_ITEM_ERROR}{e}"),
            };
            format!("### {}. {head}{more}\n{body}", i + 1)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// How `map_output` starts a failed item's body.
const MAP_ITEM_ERROR: &str = "[오류] ";

/// A map output with an item that failed (a heading line followed by the error mark). An
/// answer that itself starts so is taken as failed too, which only costs a reuse.
pub fn map_has_failed_item(output: &str) -> bool {
    let mut after_heading = false;
    for line in output.lines() {
        if after_heading && crate::node::is_error_output(line) {
            return true;
        }
        after_heading = line.starts_with("### ");
    }
    false
}

// ── Branch ──────────────────────────────────────────────────────

/// One branch rule: `name: condition`.
#[derive(Debug)]
struct BranchRule {
    name: String,
    cond: BranchCond,
}

#[derive(Debug)]
enum BranchCond {
    /// `*`, `else`, `기타`: taken when nothing above matched.
    Else,
    /// Text the input contains (case-insensitive). `"…"` forces this reading.
    Contains(String),
    /// `/pattern/`.
    Regex(regex::Regex),
    /// `field op value` on the input as JSON (`score >= 8`, `status == done`).
    Field {
        path: String,
        op: &'static str,
        value: String,
    },
}

fn branch_rules(spec: &str) -> Result<Vec<BranchRule>, String> {
    let field = regex::Regex::new(r"^([\w.가-힣]+)\s*(==|!=|>=|<=|>|<)\s*(.+)$")
        .map_err(|e| e.to_string())?;
    let mut rules = Vec::new();
    for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((name, cond)) = line.split_once(':') else {
            return Err(format!("'{line}': '이름: 조건' 형식으로 쓰세요"));
        };
        let (name, cond) = (name.trim(), cond.trim());
        if name.is_empty() {
            return Err(format!("'{line}': 가지 이름이 비어 있습니다"));
        }
        let cond = if matches!(cond, "*" | "else" | "기타" | "그 밖") {
            BranchCond::Else
        } else if cond.len() >= 2 && cond.starts_with('"') && cond.ends_with('"') {
            BranchCond::Contains(cond[1..cond.len() - 1].to_lowercase())
        } else if cond.len() >= 2 && cond.starts_with('/') && cond.ends_with('/') {
            let re = regex::RegexBuilder::new(&cond[1..cond.len() - 1])
                .size_limit(1 << 20)
                .build()
                .map_err(|e| format!("'{name}' 정규식 오류: {e}"))?;
            BranchCond::Regex(re)
        } else if let Some(c) = field.captures(cond) {
            let op = match &c[2] {
                "==" => "==",
                "!=" => "!=",
                ">=" => ">=",
                "<=" => "<=",
                ">" => ">",
                _ => "<",
            };
            BranchCond::Field {
                path: c[1].to_string(),
                op,
                value: c[3].trim().trim_matches('"').to_string(),
            }
        } else if cond.is_empty() {
            return Err(format!("'{name}': 조건이 비어 있습니다 (모든 경우는 *)"));
        } else {
            BranchCond::Contains(cond.to_lowercase())
        };
        rules.push(BranchRule {
            name: name.to_string(),
            cond,
        });
    }
    if rules.is_empty() {
        return Err("가지 규칙을 한 줄에 하나씩 쓰세요 (예: 긍정: 좋아)".to_string());
    }
    Ok(rules)
}

/// Branch names in a spec, in order, for menus (lines that do not parse are left out).
pub fn branch_names(spec: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in spec.lines() {
        if let Some((name, _)) = line.split_once(':') {
            let name = name.trim();
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

fn field_matches(text: &str, path: &str, op: &str, want: &str) -> bool {
    let Some(mut v) = json_value(text) else {
        return false;
    };
    for key in path.split('.') {
        v = match v.get(key) {
            Some(next) => next.clone(),
            None => return false,
        };
    }
    let have = value_text(&v);
    let have = have.trim();
    match (have.parse::<f64>(), want.parse::<f64>()) {
        (Ok(a), Ok(b)) => match op {
            "==" => a == b,
            "!=" => a != b,
            ">=" => a >= b,
            "<=" => a <= b,
            ">" => a > b,
            _ => a < b,
        },
        _ => match op {
            "==" => have == want,
            "!=" => have != want,
            _ => false,
        },
    }
}

/// The first branch whose condition the input meets, else the `*` branch.
pub fn choose_branch(spec: &str, text: &str) -> Result<String, String> {
    let rules = branch_rules(spec)?;
    let lower = text.to_lowercase();
    let mut fallback = None;
    for rule in &rules {
        let hit = match &rule.cond {
            BranchCond::Else => {
                fallback.get_or_insert(rule.name.clone());
                false
            }
            BranchCond::Contains(s) => lower.contains(s.as_str()),
            BranchCond::Regex(re) => re.is_match(text),
            BranchCond::Field { path, op, value } => field_matches(text, path, op, value),
        };
        if hit {
            return Ok(rule.name.clone());
        }
    }
    fallback.ok_or_else(|| {
        "어느 가지 조건에도 맞지 않습니다 (모든 경우를 받으려면 '기타: *')".to_string()
    })
}

// ── Judge ───────────────────────────────────────────────────────

/// Default criteria of a judge node with an empty prompt.
pub const JUDGE_DEFAULT_CRITERIA: &str = "정확성, 완성도, 명료성";

/// JSON Schema of a judge answer. Keys are in alphabetical order on purpose: schema-enforcing
/// decoders write them in that order, so the reasoning (`analysis`) and the per-candidate
/// `scores` come before the `winner` they justify.
pub fn judge_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "analysis": {"type": "string"},
            "scores": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "candidate": {"type": "integer"},
                        "reason": {"type": "string"},
                        "score": {"type": "number"}
                    },
                    "required": ["candidate", "reason", "score"],
                    "additionalProperties": false
                }
            },
            "winner": {"type": "integer"}
        },
        "required": ["analysis", "scores", "winner"],
        "additionalProperties": false
    })
}

/// The instruction a judge node sends: criteria plus how to answer. With no criteria of
/// its own the defaults are in the screen's language (`Lang::instruction`), and so are
/// the analysis and reasons; criteria written in the node set their language.
pub fn judge_prompt(lang: crate::i18n::Lang, criteria: &str, count: usize) -> String {
    let (criteria, language) = if criteria.trim().is_empty() {
        let defaults = lang.instruction(
            JUDGE_DEFAULT_CRITERIA,
            "accuracy, completeness, clarity",
            false,
        );
        (defaults, lang.english_name().to_string())
    } else {
        (
            criteria.trim().to_string(),
            "the language of the criteria".to_string(),
        )
    };
    format!(
        "You are a strict, impartial judge. The reference data holds {count} candidate answers, \
         labelled \"candidate N\". Score each one from 0 to 10 against these criteria:\n{criteria}\n\
         Judge the content, not the length or the order. Answer with a JSON object: \"analysis\" \
         (a short comparison), \"scores\" (one entry per candidate: \"candidate\" number, \"reason\" \
         with concrete fixes, \"score\"), then \"winner\" (the best candidate's number). Write the \
         analysis and reasons in {language}."
    )
}

/// Context labels of the candidates, 1-based like the judge's answer.
pub fn judge_label(n: usize, title: &str) -> String {
    format!("candidate {n}: {title}")
}

/// One graded candidate.
#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub candidate: usize,
    pub title: String,
    pub score: f64,
    pub reason: String,
}

/// A checked judge answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub analysis: String,
    pub grades: Vec<Grade>,
    /// 1-based index into the inputs.
    pub winner: usize,
}

impl Verdict {
    pub fn best_score(&self) -> f64 {
        self.grades
            .iter()
            .find(|g| g.candidate == self.winner)
            .map_or(0.0, |g| g.score)
    }

    /// The node output: the verdict plus the winning text, as JSON so later nodes can read
    /// `{{평가.best_output}}`, `{{평가.score}}` and so on.
    pub fn to_output(&self, inputs: &[InputDoc]) -> String {
        let best = inputs.get(self.winner - 1);
        let scores: Vec<Value> = self
            .grades
            .iter()
            .map(|g| {
                json!({
                    "candidate": g.candidate,
                    "title": g.title,
                    "score": g.score,
                    "reason": g.reason,
                })
            })
            .collect();
        let out = json!({
            "winner": self.winner,
            "winner_title": best.map(|b| b.title.clone()).unwrap_or_default(),
            "score": self.best_score(),
            "analysis": self.analysis,
            "scores": scores,
            "best_output": best.map(|b| b.text.clone()).unwrap_or_default(),
        });
        serde_json::to_string_pretty(&out).unwrap_or_default()
    }
}

/// Reads a judge answer against its inputs. Scores are clamped to 0-10; candidates the
/// judge skipped get no grade; a winner that is out of range or missing becomes the best
/// scored candidate, so a sloppy answer still names an existing input.
pub fn judge_verdict(text: &str, inputs: &[InputDoc]) -> Result<Verdict, String> {
    let v = json_value(text).ok_or_else(|| "평가 답에 JSON이 없습니다".to_string())?;
    let analysis = v.get("analysis").map(value_text).unwrap_or_default();
    let mut grades: Vec<Grade> = Vec::new();
    for item in v
        .get("scores")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(n) = item.get("candidate").and_then(Value::as_u64) else {
            continue;
        };
        let n = n as usize;
        if n == 0 || n > inputs.len() || grades.iter().any(|g| g.candidate == n) {
            continue;
        }
        let score = item.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        grades.push(Grade {
            candidate: n,
            title: inputs[n - 1].title.clone(),
            score: if score.is_finite() {
                score.clamp(0.0, 10.0)
            } else {
                0.0
            },
            reason: item.get("reason").map(value_text).unwrap_or_default(),
        });
    }
    if grades.is_empty() {
        return Err("평가 답에 후보 점수가 없습니다".to_string());
    }
    let named = v
        .get("winner")
        .and_then(Value::as_u64)
        .map(|w| w as usize)
        .filter(|w| grades.iter().any(|g| g.candidate == *w));
    let winner = named.unwrap_or_else(|| {
        grades
            .iter()
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .map_or(1, |g| g.candidate)
    });
    Ok(Verdict {
        analysis,
        grades,
        winner,
    })
}

/// What candidate `n` is told, read back from a judge node's saved output.
pub fn output_feedback(output: &str, n: usize) -> Option<String> {
    let v = json_value(output)?;
    let mut out = String::new();
    let grade = v
        .get("scores")?
        .as_array()?
        .iter()
        .find(|g| g.get("candidate").and_then(Value::as_u64) == Some(n as u64));
    if let Some(g) = grade {
        let score = g.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        let reason = g.get("reason").map(value_text).unwrap_or_default();
        out.push_str(&format!("Score {score}/10. {}\n", reason.trim()));
    }
    if let Some(a) = v.get("analysis").map(value_text) {
        out.push_str(a.trim());
    }
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// Best score in a judge node's saved output (None when it is not a verdict).
pub fn output_score(output: &str) -> Option<f64> {
    json_value(output)?.get("score")?.as_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs(items: &[(&str, &str)]) -> Vec<InputDoc> {
        items
            .iter()
            .map(|(t, x)| InputDoc {
                title: t.to_string(),
                text: x.to_string(),
            })
            .collect()
    }

    #[test]
    fn templates_fill_numbers_titles_fields_and_all() {
        let inputs = docs(&[
            ("요약", "짧은 요약"),
            (
                "추출",
                r#"{"회사": "ACME", "조항": ["a", "b"], "n": 3, "중첩": {"x": 1}}"#,
            ),
        ]);
        let got = render_template(
            "{{1}} / {{요약}} / {{추출.회사}} / {{2.n}} / {{추출.중첩.x}}\n{{추출.조항}}",
            &inputs,
        )
        .unwrap();
        assert_eq!(got, "짧은 요약 / 짧은 요약 / ACME / 3 / 1\na\nb");
        assert!(
            render_template("{{input}}", &inputs)
                .unwrap()
                .starts_with("짧은 요약\n\n{")
        );
        assert_eq!(render_template("no braces", &inputs).unwrap(), "no braces");
        assert_eq!(
            render_template("open {{ end", &inputs).unwrap(),
            "open {{ end"
        );
    }

    #[test]
    fn unknown_placeholders_are_errors_naming_the_inputs() {
        let inputs = docs(&[("요약", "x")]);
        let e = render_template("{{3}} {{없음}} {{요약.f}}", &inputs).unwrap_err();
        assert!(
            e.contains("{{3}}") && e.contains("{{없음}}") && e.contains("{{요약.f}}"),
            "{e}"
        );
        assert!(e.contains("1=요약"), "{e}");
    }

    #[test]
    fn titles_with_dots_still_resolve() {
        let inputs = docs(&[("v1.2", r#"{"k": "ok"}"#)]);
        assert_eq!(render_template("{{v1.2.k}}", &inputs).unwrap(), "ok");
    }

    #[test]
    fn merge_puts_inputs_under_titles() {
        let inputs = docs(&[("A", "a\n"), ("B", ""), ("C", "c")]);
        assert_eq!(merge("", &inputs), "## A\na\n\n## C\nc");
        assert!(merge("머리말", &inputs).starts_with("머리말\n\n## A"));
    }

    #[test]
    fn regex_lists_or_replaces() {
        let text = "a@x.com, b@y.org";
        assert_eq!(regex_apply(r"(\w+)@", text).unwrap(), "a\nb");
        assert_eq!(
            regex_apply(r"\w+@\w+\.\w+", text).unwrap(),
            "a@x.com\nb@y.org"
        );
        assert_eq!(
            regex_apply("(\\w+)@(\\w+)\n=> $2:$1", text).unwrap(),
            "x:a.com, y:b.org"
        );
        assert!(regex_apply("zzz", text).unwrap_err().contains("없습니다"));
        assert!(regex_apply("(", text).unwrap_err().contains("정규식 오류"));
        assert!(regex_apply("", text).is_err());
    }

    #[test]
    fn wait_specs_parse() {
        use chrono::TimeZone;
        let now = chrono::Local
            .with_ymd_and_hms(2026, 11, 3, 14, 0, 0)
            .single()
            .unwrap();
        let secs = |s: &str| wait_duration(s, now).map(|d| d.as_secs());
        assert_eq!(secs("90"), Ok(90));
        assert_eq!(secs("90s"), Ok(90));
        assert_eq!(secs("5m"), Ok(300));
        assert_eq!(secs("2h"), Ok(7200));
        assert_eq!(secs("14:30"), Ok(1800));
        assert_eq!(secs("13:00"), Ok(23 * 3600), "past times mean tomorrow");
        assert!(secs("25h").is_err());
        assert!(secs("soon").is_err());
        assert!(secs("5d").is_err());
    }

    #[test]
    fn field_lines_become_a_strict_schema() {
        let s = field_schema("회사명: 계약 상대\n금액 (number): 총액\n조항 (list)\n\n").unwrap();
        assert_eq!(s["type"], "object");
        assert_eq!(s["additionalProperties"], false);
        assert_eq!(s["required"], json!(["회사명", "금액", "조항"]));
        assert_eq!(s["properties"]["금액"]["type"], "number");
        assert_eq!(s["properties"]["조항"]["items"]["type"], "string");
        assert_eq!(s["properties"]["회사명"]["description"], "계약 상대");
    }

    #[test]
    fn a_json_schema_spec_is_used_as_is() {
        let s = field_schema(r#"{"type":"object","properties":{"a":{"type":"string"}}}"#).unwrap();
        assert_eq!(s["properties"]["a"]["type"], "string");
        assert!(field_schema("{not json").is_err());
        assert!(field_schema("[1,2]").is_err());
    }

    #[test]
    fn bad_specs_say_why() {
        assert!(field_schema("   \n").unwrap_err().contains("한 줄에 하나"));
        assert!(field_schema("a (date): x").unwrap_err().contains("date"));
    }

    #[test]
    fn json_answers_are_found_and_normalized() {
        let got = json_answer("물론입니다:\n```json\n{\"a\": 1}\n```").unwrap();
        assert_eq!(got, "{\n  \"a\": 1\n}");
        assert!(json_answer("no json here").is_err());
        assert!(json_answer("{broken").is_err());
    }

    #[test]
    fn judge_verdicts_are_checked_against_the_inputs() {
        let inputs = docs(&[("A", "첫 답"), ("B", "둘째 답")]);
        let v = judge_verdict(
            r#"{"analysis":"B가 낫다","scores":[{"candidate":1,"reason":"근거 없음","score":4},{"candidate":2,"reason":"좋음","score":8.5}],"winner":2}"#,
            &inputs,
        )
        .unwrap();
        assert_eq!(v.winner, 2);
        assert_eq!(v.best_score(), 8.5);
        assert_eq!(v.grades[0].title, "A");
        let out = json_value(&v.to_output(&inputs)).unwrap();
        assert_eq!(out["best_output"], "둘째 답");
        assert_eq!(out["winner_title"], "B");
        assert_eq!(output_score(&v.to_output(&inputs)), Some(8.5));
        let fb = output_feedback(&v.to_output(&inputs), 1).unwrap();
        assert!(fb.starts_with("Score 4/10. 근거 없음"), "{fb}");
        assert!(fb.contains("B가 낫다"));
        assert!(output_feedback("not a verdict", 1).is_none());
    }

    #[test]
    fn sloppy_judges_still_name_a_real_candidate() {
        let inputs = docs(&[("A", "a"), ("B", "b")]);
        // Out-of-range winner, an unknown candidate, a duplicate, and a score above 10.
        let v = judge_verdict(
            r#"{"scores":[{"candidate":1,"score":3},{"candidate":9,"score":10},{"candidate":2,"score":42},{"candidate":2,"score":0}],"winner":7}"#,
            &inputs,
        )
        .unwrap();
        assert_eq!(v.grades.len(), 2);
        assert_eq!(v.winner, 2);
        assert_eq!(v.best_score(), 10.0);
        assert!(judge_verdict(r#"{"scores":[]}"#, &inputs).is_err());
        assert!(judge_verdict("no json", &inputs).is_err());
    }

    #[test]
    fn judge_schema_puts_reasoning_before_the_winner() {
        let s = judge_schema();
        let keys: Vec<&String> = s["properties"].as_object().unwrap().keys().collect();
        let pos = |k: &str| keys.iter().position(|x| *x == k).unwrap();
        assert!(pos("analysis") < pos("winner"));
        assert!(pos("scores") < pos("winner"));
        use crate::i18n::Lang;
        assert!(judge_prompt(Lang::Ko, "", 2).contains(JUDGE_DEFAULT_CRITERIA));
        assert!(judge_prompt(Lang::Ko, "", 3).contains("3 candidate"));
        // I3: the defaults and the reasons follow the screen, own criteria their own words.
        let de = judge_prompt(Lang::De, "", 2);
        assert!(de.contains("accuracy, completeness, clarity") && de.contains("in German."));
        assert!(!de.contains(JUDGE_DEFAULT_CRITERIA), "{de}");
        let own = judge_prompt(Lang::De, "Kürze", 2);
        assert!(own.contains("Kürze") && own.contains("the language of the criteria"));
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "symphony-files-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        dir
    }

    #[test]
    fn file_nodes_stay_inside_their_folder() {
        let dir = temp_dir("safe");
        for bad in [
            "../x.txt",
            "..\\x.txt",
            "sub/../../x.txt",
            "C:\\Windows\\win.ini",
            "/etc/passwd",
            "",
        ] {
            assert!(safe_path(&dir, bad).is_err(), "{bad} was allowed");
        }
        assert!(
            safe_path(std::path::Path::new(""), "a.txt")
                .unwrap_err()
                .contains("폴더")
        );
        // First layer: the path itself is refused before touching the disk.
        assert!(
            safe_path(&dir, "../x.txt")
                .unwrap_err()
                .contains("상대 경로")
        );
        // Second layer: a link inside the folder pointing out of it does not escape.
        #[cfg(windows)]
        {
            let outside = dir.with_extension("outside");
            std::fs::create_dir_all(&outside).unwrap();
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(dir.join("link"))
                .arg(&outside)
                .output()
                .is_ok_and(|o| o.status.success());
            assert!(made, "could not make a junction for the test");
            assert!(safe_path(&dir, "link/x.txt").unwrap_err().contains("밖"));
            let _ = std::fs::remove_dir(dir.join("link"));
            let _ = std::fs::remove_dir_all(&outside);
        }
        let written = write_file(&dir, "sub/메모.txt", "첫 글").unwrap();
        assert!(written.ends_with("메모.txt"));
        // Never overwritten: the second write gets a new name.
        let again = write_file(&dir, "sub/메모.txt", "둘째 글").unwrap();
        assert!(again.ends_with("메모 (2).txt"), "{again}");
        assert_eq!(read_files(&dir, "sub/메모.txt").unwrap(), "첫 글");
        let both = read_files(&dir, "sub/메모.txt\nsub/메모 (2).txt").unwrap();
        assert_eq!(
            both,
            "## sub/메모.txt\n첫 글\n\n## sub/메모 (2).txt\n둘째 글"
        );
        assert!(read_files(&dir, "없는.txt").is_err());
        std::fs::write(dir.join("bin.dat"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_files(&dir, "bin.dat").unwrap_err().contains("UTF-8"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_inputs_cannot_break_the_request() {
        let inputs = docs(&[("a", "line one\n\"quoted\"\nX-Evil: 1")]);
        let spec = render_http(
            "POST https://h.example/x?q={{1}}\nX-Note: {{1}}\n\n{\"text\": \"{{1}}\"}",
            &inputs,
        )
        .unwrap();
        let req = parse_http(&spec).unwrap();
        assert_eq!(req.headers.len(), 1, "{:?}", req.headers);
        let body: serde_json::Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body["text"], "line one\n\"quoted\"\nX-Evil: 1");
        assert!(wait_duration("9999999999999999h", chrono::Local::now()).is_err());
    }

    #[test]
    fn parallel_saves_never_share_a_name() {
        let dir = temp_dir("race");
        let handles: Vec<_> = (0..6)
            .map(|i| {
                let d = dir.clone();
                std::thread::spawn(move || write_file(&d, "same.txt", &format!("{i}")).unwrap())
            })
            .collect();
        let mut paths: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), 6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_specs_parse_method_headers_and_body() {
        let s = parse_http(
            "post https://api.example/x\nAuthorization: Bearer t\nX-A: 1\n\n{\"a\": 1}\n",
        )
        .unwrap();
        assert_eq!(s.method, "POST");
        assert_eq!(s.url, "https://api.example/x");
        assert_eq!(
            s.headers,
            vec![
                ("Authorization".to_string(), "Bearer t".to_string()),
                ("X-A".to_string(), "1".to_string())
            ]
        );
        assert_eq!(s.body, "{\"a\": 1}");
        let g = parse_http("https://example.org/feed").unwrap();
        assert_eq!((g.method.as_str(), g.body.as_str()), ("GET", ""));
        assert!(parse_http("FETCH https://x").is_err());
        assert!(parse_http("ftp://x").is_err());
        assert!(parse_http("GET https://x\nno colon here").is_err());
    }

    #[test]
    fn env_placeholders_need_the_prefix() {
        // Tests run on many threads: each name here is read by this test only, and the
        // Windows environment calls take a lock, so no other thread sees it half-written.
        unsafe { std::env::set_var("SYMPHONY_TEST_TOKEN", "tok-1") };
        assert_eq!(
            fill_env("Bearer {{env:SYMPHONY_TEST_TOKEN}}").unwrap(),
            "Bearer tok-1"
        );
        assert!(
            fill_env("{{env:ANTHROPIC_API_KEY}}")
                .unwrap_err()
                .contains("SYMPHONY_")
        );
        assert!(fill_env("{{env:SYMPHONY_NOT_SET_ANYWHERE}}").is_err());
        assert_eq!(fill_env("no vars {{input}}").unwrap(), "no vars {{input}}");
    }

    #[test]
    fn wait_offpeak_waits_for_the_discount() {
        use chrono::{TimeZone, Utc};
        let peak = Utc
            .with_ymd_and_hms(2026, 11, 4, 8, 0, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(wait_duration("할인", peak).unwrap().as_secs(), 2 * 3600);
        let free = Utc
            .with_ymd_and_hms(2026, 11, 4, 12, 0, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(wait_duration("offpeak", free).unwrap().as_secs(), 0);
    }

    #[test]
    fn map_items_come_from_arrays_or_lines() {
        assert_eq!(
            split_items(r#"["a", 2, {"k": 1}, ""]"#),
            vec!["a", "2", r#"{"k":1}"#]
        );
        assert_eq!(
            split_items("- 사과\n\n* 배\n• 감\n1. 포도\n2) 귤\n그냥 줄"),
            vec!["사과", "배", "감", "포도", "귤", "그냥 줄"]
        );
        // Headings, rules, fences and table rules are not items.
        assert_eq!(
            split_items(
                "## 1. 이해도 확인 질문 (5개)\n1. 첫 질문\n---\n```\n|---|:--:|\n- 둘째\n#태그 줄"
            ),
            vec!["첫 질문", "둘째", "#태그 줄"]
        );
        // Not JSON after all: read as lines.
        assert_eq!(split_items("[메모] 하나\n둘"), vec!["[메모] 하나", "둘"]);
        assert!(split_items("  \n ").is_empty());
    }

    #[test]
    fn map_prompts_and_output_keep_item_order() {
        assert_eq!(
            item_prompt("{{index}}번: {{item}} 소개", "배", 2),
            "2번: 배 소개"
        );
        assert_eq!(item_prompt("한 줄로 소개", "배", 1), "한 줄로 소개\n\n배");
        let out = map_output(
            &["a".to_string(), "b".to_string()],
            &[Ok("A".to_string()), Err("시간 초과".to_string())],
        );
        assert_eq!(out, "### 1. a\nA\n\n### 2. b\n[오류] 시간 초과");
    }

    #[test]
    fn branches_pick_the_first_rule_that_matches() {
        let spec =
            "긍정: 좋아\n오류: /err(or)?\\b/\n높음: score >= 8\n완료: status == done\n기타: *";
        assert_eq!(choose_branch(spec, "정말 좋아요").unwrap(), "긍정");
        assert_eq!(
            choose_branch(spec, "an ERROR? no: error here").unwrap(),
            "오류"
        );
        assert_eq!(choose_branch(spec, r#"{"score": 8.0}"#).unwrap(), "높음");
        assert_eq!(choose_branch(spec, r#"{"score": "9"}"#).unwrap(), "높음");
        assert_eq!(choose_branch(spec, r#"{"score": 7.9}"#).unwrap(), "기타");
        assert_eq!(
            choose_branch(spec, r#"{"status": "done"}"#).unwrap(),
            "완료"
        );
        assert_eq!(choose_branch(spec, "아무 말").unwrap(), "기타");
        assert_eq!(
            branch_names(spec),
            vec!["긍정", "오류", "높음", "완료", "기타"]
        );
    }

    #[test]
    fn branch_rules_say_what_is_wrong() {
        assert!(choose_branch("a: x", "y").unwrap_err().contains("기타: *"));
        assert!(
            choose_branch("규칙 없음", "y")
                .unwrap_err()
                .contains("이름: 조건")
        );
        assert!(choose_branch("a: /(/", "y").unwrap_err().contains("정규식"));
        assert!(
            choose_branch("a:", "y")
                .unwrap_err()
                .contains("조건이 비어")
        );
        assert!(choose_branch("", "y").is_err());
        // Quotes force plain text even when it looks like a comparison.
        assert_eq!(choose_branch("q: \"a > b\"", "if a > b").unwrap(), "q");
        // Nested fields; a missing field does not match.
        assert_eq!(
            choose_branch("in: a.b == 1\n기타: *", r#"{"a": {"b": 1}}"#).unwrap(),
            "in"
        );
        assert_eq!(
            choose_branch("in: a.c == 1\n기타: *", r#"{"a": {"b": 1}}"#).unwrap(),
            "기타"
        );
    }

    #[test]
    fn mock_answers_the_judge_schema_offline() {
        let inputs = docs(&[("A", "a"), ("B", "b")]);
        use crate::llm::LlmClient as _;
        let req = crate::llm::LlmRequest::new(
            judge_prompt(crate::i18n::Lang::Ko, "", 2),
            vec![],
            "mock".to_string(),
        )
        .with_schema(judge_schema());
        let answer = crate::llm::MockClient::new(0).generate(&req).unwrap();
        let v = judge_verdict(&answer, &inputs).unwrap();
        assert_eq!((v.winner, v.best_score()), (1, 5.0));
    }

    /// Run variables in an HTTP node are escaped like inputs and never read again: a quote
    /// kept the JSON body valid, a newline added no header, and `{{env:…}}` or `{{1}}` in a
    /// value stayed text.
    #[test]
    fn http_variables_are_escaped_and_read_once() {
        let vars = vec![crate::store::RunVar {
            name: "msg".to_string(),
            value: "He said \"hi\"\nX-Evil: 1 {{env:SYMPHONY_T}} {{1}}".to_string(),
        }];
        let inputs = docs(&[("a", "INPUT")]);
        let spec = render_http_vars(
            "POST https://h.example/x\nX-Note: {{var.msg}}\n\n{\"text\": \"{{var.msg}}\"}",
            &inputs,
            &vars,
        )
        .unwrap();
        let req = parse_http(&spec).unwrap();
        assert_eq!(req.headers.len(), 1, "{:?}", req.headers);
        let body: serde_json::Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body["text"], vars[0].value.as_str());
        assert!(!spec.contains("INPUT"), "a value was read again: {spec}");
    }

    /// A value filled into the address is percent-encoded: `&`, `#`, `+` and `../` in an
    /// answer stayed live and added parameters, cut the address or climbed the path. A
    /// placeholder that is the whole address (a link from the input) is kept as it is.
    #[test]
    fn values_in_the_address_are_percent_encoded() {
        let inputs = [InputDoc {
            title: "q".to_string(),
            text: "a&b=1#c+d ../e".to_string(),
        }];
        let spec = "GET https://api.example.com/find/{{input}}?q={{input}}\nX-Note: {{input}}";
        let req = parse_http(&render_http_vars(spec, &inputs, &[]).unwrap()).unwrap();
        assert_eq!(
            req.url,
            "https://api.example.com/find/a%26b%3D1%23c%2Bd%20..%2Fe?q=a%26b%3D1%23c%2Bd%20..%2Fe"
        );
        assert_eq!(req.headers[0].1, "a&b=1#c+d ../e", "headers are not URLs");
        let link = [InputDoc {
            title: "u".to_string(),
            text: "https://example.org/a?b=1".to_string(),
        }];
        let req = parse_http(&render_http_vars("GET {{input}}", &link, &[]).unwrap()).unwrap();
        assert_eq!(req.url, "https://example.org/a?b=1");
        let req =
            parse_http(&render_http_vars("POST {{input}}/x?y={{1}}", &link, &[]).unwrap()).unwrap();
        assert_eq!(
            req.url,
            "https://example.org/a?b=1/x?y=https%3A%2F%2Fexample.org%2Fa%3Fb%3D1"
        );
    }

    /// F8: a run variable in the address keeps its `/`, `?`, `&` and `=` (a spec written
    /// before 12-12 with `{{var.path}}` = `v1/users?limit=10` went to `v1%2Fusers…`); what
    /// cannot stand in an address is still encoded, and an input's value still is, whole.
    #[test]
    fn a_run_variable_keeps_its_address_structure() {
        let vars = vec![
            crate::store::RunVar {
                name: "path".to_string(),
                value: "v1/users?limit=10&sort=name".to_string(),
            },
            crate::store::RunVar {
                name: "q".to_string(),
                value: "a b\"<>\n가".to_string(),
            },
        ];
        let inputs = docs(&[("a", "x/y&z=1")]);
        let spec = "GET https://api.example.com/{{var.path}}&q={{var.q}}&in={{input}}";
        let req = parse_http(&render_http_vars(spec, &inputs, &vars).unwrap()).unwrap();
        assert_eq!(
            req.url,
            "https://api.example.com/v1/users?limit=10&sort=name&q=a%20b%22%3C%3E%0A%EA%B0%80&in=x%2Fy%26z%3D1"
        );
    }

    /// A clock-time wait lands on the next such time on the wall clock: across a change to
    /// summer time "tomorrow 09:00" is 23 hours away, not 24.
    #[test]
    fn a_clock_wait_follows_the_wall_clock_over_a_time_change() {
        use chrono::{NaiveDate, NaiveTime};
        let day = |d: u32, h: u32| {
            NaiveDate::from_ymd_opt(2026, 3, d)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap()
        };
        // The clocks go forward an hour at 02:00 on the 29th.
        let resolve = |w: chrono::NaiveDateTime| {
            let plain = w.and_utc().timestamp();
            Some(if w >= day(29, 2) { plain - 3600 } else { plain })
        };
        let now = day(28, 10);
        let now_ts = resolve(now).unwrap();
        let nine = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
        assert_eq!(secs_until_clock(now, now_ts, nine, resolve), Ok(22 * 3600));
        let eleven = NaiveTime::from_hms_opt(11, 0, 0).unwrap();
        assert_eq!(secs_until_clock(now, now_ts, eleven, resolve), Ok(3600));
    }
}
