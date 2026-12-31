//! Company forms filled in (W2, E3). A save node may name a Word (.docx, .dotx) or Excel
//! (.xlsx, .xltx) file of the company's own: the file it saves is a copy of that form with
//! its `{{name}}` places filled from the text being saved; the logo, styles, page setup,
//! formulas and the rest stay as they are. The form itself is never written to.
//!
//! The places are named like the template node's: `{{input}}` the whole text, `{{name}}` a
//! field of the JSON in the text (`{{a.b}}`, `{{items.0.name}}`), `{{2.name}}` a field of
//! its second JSON value (the second input's, when several are joined), `{{표}}` its table.
//! A table row (Word) or a sheet row (Excel) holding `{{#items}}` … `{{/items}}` is made
//! once for each item of the list, `{{name}}` in it naming the item's fields. A place the
//! text cannot fill is an error, never left empty.

use crate::filegen::Block;
use crate::reportdesign::Design;
use regex::Regex;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormKind {
    Word,
    Excel,
}

/// The files a form may be.
pub(crate) const FORM_EXTENSIONS: &[&str] = &["docx", "dotx", "xlsx", "xltx"];

/// Forms with macros: a copy carries them along.
const MACRO_EXTENSIONS: &[&str] = &["docm", "dotm", "xlsm", "xltm"];

fn extension(path: &str) -> String {
    Path::new(path.trim())
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub(crate) fn kind_of(path: &str) -> Option<FormKind> {
    match extension(path).as_str() {
        "docx" | "dotx" => Some(FormKind::Word),
        "xlsx" | "xltx" => Some(FormKind::Excel),
        _ => None,
    }
}

/// The extension of the files a form makes (`.docx` for a `.dotx` too).
pub(crate) fn made_extension(form: &str) -> &'static str {
    match kind_of(form) {
        Some(FormKind::Excel) => "xlsx",
        _ => "docx",
    }
}

/// Whether a form fills this saved file: a Word form a `.docx`, an Excel form an `.xlsx`.
pub(crate) fn fills(form: &str, target: &Path) -> bool {
    kind_of(form).is_some()
        && target.extension().is_some_and(|e| {
            e.to_string_lossy()
                .eq_ignore_ascii_case(made_extension(form))
        })
}

/// Why a file cannot be a form, if it cannot: on a network or device path (opening it
/// sends this PC's sign-in to the server), a file with macros, or not a Word or Excel file.
pub(crate) fn refusal(path: &str) -> Option<String> {
    let path = path.trim();
    if crate::media::is_network_path(path) || path.starts_with(r"\??\") {
        return Some("양식 파일이 네트워크·장치 경로에 있어 쓰지 않습니다".to_string());
    }
    if MACRO_EXTENSIONS.contains(&extension(path).as_str()) {
        return Some("매크로가 든 양식(.docm·.xlsm·.dotm·.xltm)은 쓰지 않습니다".to_string());
    }
    if kind_of(path).is_none() {
        return Some("양식은 .docx·.dotx·.xlsx·.xltx 파일만 쓸 수 있습니다".to_string());
    }
    None
}

/// A filled form.
#[derive(Debug)]
pub(crate) struct Filled {
    /// The new file.
    pub(crate) bytes: Vec<u8>,
    /// The places the text has a name for and nothing in it: they are blank in the file.
    pub(crate) blank: Vec<String>,
}

/// The line on a form's blank places (none: all of them hold something).
pub(crate) fn blank_line(lang: crate::i18n::Lang, blank: &[String]) -> Option<String> {
    let names: Vec<&str> = blank.iter().map(String::as_str).collect();
    (!names.is_empty()).then(|| {
        crate::i18n::t(lang, "빈 자리 {n}개: {names}")
            .replace("{n}", &names.len().to_string())
            .replace("{names}", &crate::state::some_names(&names))
    })
}

/// The form at `path` filled from `text`.
pub(crate) fn fill_file(path: &str, text: &str, design: &Design) -> Result<Filled, String> {
    if let Some(why) = refusal(path) {
        return Err(why);
    }
    let path = path.trim();
    fill_parts(path, read_form(path)?, text, design)
}

fn read_form(path: &str) -> Result<Vec<Part>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("양식 파일을 읽지 못했습니다: {e}"))?
        .len();
    if size > crate::attach::MAX_OFFICE_BYTES {
        return Err("양식 파일이 너무 큽니다".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("양식 파일을 읽지 못했습니다: {e}"))?;
    unpack(&bytes)
}

/// `fill_file` on a form's bytes.
#[cfg(test)]
pub(crate) fn fill(
    name: &str,
    bytes: &[u8],
    text: &str,
    design: &Design,
) -> Result<Vec<u8>, String> {
    fill_parts(name, unpack(bytes)?, text, design).map(|filled| filled.bytes)
}

/// Fills an opened form (`name` tells Word from Excel).
fn fill_parts(
    name: &str,
    mut parts: Vec<Part>,
    text: &str,
    design: &Design,
) -> Result<Filled, String> {
    let kind = kind_of(name)
        .ok_or_else(|| "양식은 .docx·.dotx·.xlsx·.xltx 파일만 쓸 수 있습니다".to_string())?;
    check(&mut parts)?;
    let values = Values::of(text);
    let mut report = Report::default();
    let ink = crate::reportview::Ink::new(design);
    match kind {
        FormKind::Word => fill_word(&mut parts, &values, &ink, &mut report),
        FormKind::Excel => {
            crate::formsheet::fill_excel(&mut parts, &values, &ink, &mut report)?;
        }
    }
    report.result()?;
    Ok(Filled {
        bytes: pack(&parts)?,
        blank: report.blank,
    })
}

/// The parts of a form's text that hold places, a repeated row's in one piece.
pub(crate) fn form_words(path: &str) -> Result<Vec<String>, String> {
    if let Some(why) = refusal(path) {
        return Err(why);
    }
    let path = path.trim();
    let mut parts = read_form(path)?;
    check(&mut parts)?;
    if kind_of(path) == Some(FormKind::Excel) {
        return Ok(crate::formsheet::words_with_places(&parts));
    }
    let mut out = Vec::new();
    for part in &parts {
        let drawn = crate::formsheet::drawn_words(&part.name);
        if !drawn && !is_word_text_part(&part.name) {
            continue;
        }
        let xml = String::from_utf8_lossy(&part.bytes);
        let text = word_text(&xml, if drawn { &DRAWN } else { &WORD });
        let rows = marked_rows(&xml, &text);
        let mut told = vec![false; rows.len()];
        for para in &text.paras {
            // A repeated row in one piece, where it stands.
            if let Some(i) = rows
                .iter()
                .position(|r| r.0 <= para.start && para.start < r.1)
            {
                if !std::mem::replace(&mut told[i], true) {
                    out.push(words_in(&xml, &text, rows[i]));
                }
                continue;
            }
            let words = para_words(&xml, &text, para);
            if words.contains("{{") {
                out.push(words);
            }
        }
    }
    Ok(out)
}

/// A paragraph's words, whatever runs they are split over.
fn para_words(xml: &str, text: &WordText, para: &Para) -> String {
    para.slots
        .iter()
        .map(|s| text.slots[*s].body)
        .map(|(a, b)| crate::officeread::unescape(&xml[a..b]))
        .collect()
}

/// The words of each paragraph of a part.
pub(crate) fn run_words(xml: &str, d: &Dialect) -> Vec<String> {
    let text = word_text(xml, d);
    text.paras
        .iter()
        .map(|p| para_words(xml, &text, p))
        .collect()
}

impl crate::state::App {
    /// The company form a save node fills (picked in the inspector).
    pub(crate) fn set_form_file(&mut self, id: usize, path: &str) {
        let lang = self.config.lang;
        if let Some(why) = refusal(path) {
            self.status = crate::i18n::translated(lang, &why);
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        if !matches!(
            node.mode,
            crate::node::NodeMode::SystemWrite | crate::node::NodeMode::FileWrite
        ) {
            return;
        }
        self.push_undo();
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.form_file = Some(path.trim().to_string());
        }
        self.mark_dirty();
        self.status = crate::i18n::t(lang, "양식 파일을 정했습니다: {name}")
            .replace("{name}", &crate::attach::file_name(path));
    }
}

// ── The package ─────────────────────────────────────────────────

pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

fn unpack(bytes: &[u8]) -> Result<Vec<Part>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "양식 파일을 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
    // What all the parts unpack to: a small file of packed parts unpacked to gigabytes.
    let mut left = crate::attach::MAX_TOTAL_XML_BYTES as u64;
    let mut parts = Vec::new();
    for i in 0..zip.len() {
        let file = zip
            .by_index(i)
            .map_err(|_| "양식 파일을 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
        if file.is_dir() {
            continue;
        }
        let name = file
            .name()
            .map_err(|_| "양식 파일을 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?
            .to_string();
        let mut body = Vec::new();
        file.take(left + 1)
            .read_to_end(&mut body)
            .map_err(|_| "양식 파일을 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
        if body.len() as u64 > left {
            return Err("양식 파일의 내용이 너무 큽니다".to_string());
        }
        left -= body.len() as u64;
        parts.push(Part { name, bytes: body });
    }
    Ok(parts)
}

fn pack(parts: &[Part]) -> Result<Vec<u8>, String> {
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for part in parts {
        out.start_file(
            part.name.as_str(),
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .map_err(|e| format!("파일 만들기 실패: {e}"))?;
        out.write_all(&part.bytes)
            .map_err(|e| format!("파일 만들기 실패: {e}"))?;
    }
    out.finish()
        .map(|c| c.into_inner())
        .map_err(|e| format!("파일 만들기 실패: {e}"))
}

pub(crate) fn text_of(parts: &[Part], name: &str) -> Option<String> {
    parts
        .iter()
        .find(|p| p.name == name)
        .map(|p| String::from_utf8_lossy(&p.bytes).into_owned())
}

pub(crate) fn set_text(parts: &mut [Part], name: &str, text: String) {
    if let Some(p) = parts.iter_mut().find(|p| p.name == name) {
        p.bytes = text.into_bytes();
    }
}

static RELATIONSHIP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<Relationship\b[^>]*>").unwrap());

/// Refuses a form with macros or with links Word or Excel follow by themselves when the
/// saved file is opened (a template on a server, a linked picture, a data connection):
/// that sends this PC's sign-in, or tells someone the file was opened. A link to its
/// template on this PC (Word writes one into most files) is taken out.
fn check(parts: &mut [Part]) -> Result<(), String> {
    let types = text_of(parts, "[Content_Types].xml").unwrap_or_default();
    if types.contains("macroEnabled")
        || parts
            .iter()
            .any(|p| p.name.to_ascii_lowercase().ends_with("vbaproject.bin"))
    {
        return Err("매크로가 든 양식(.docm·.xlsm·.dotm·.xltm)은 쓰지 않습니다".to_string());
    }
    if parts.iter().any(|p| p.name == "xl/connections.xml") {
        return Err("양식에 데이터 연결이 있어 쓰지 않습니다".to_string());
    }
    let mut template_link = false;
    for part in parts.iter_mut().filter(|p| p.name.ends_with(".rels")) {
        let xml = String::from_utf8_lossy(&part.bytes).into_owned();
        let mut kept = String::with_capacity(xml.len());
        let mut at = 0;
        for tag in RELATIONSHIP.find_iter(&xml) {
            let t = tag.as_str();
            let outside = crate::officeread::attr(t, "TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("External"));
            let kind = crate::officeread::attr(t, "Type").unwrap_or("");
            if !outside || kind.ends_with("/hyperlink") {
                continue;
            }
            if kind.ends_with("/attachedTemplate") {
                kept.push_str(&xml[at..tag.start()]);
                at = tag.end();
                template_link = true;
                continue;
            }
            let target =
                crate::officeread::unescape(crate::officeread::attr(t, "Target").unwrap_or(""));
            return Err(format!("양식에 바깥 연결이 있어 쓰지 않습니다: {target}"));
        }
        if at > 0 {
            kept.push_str(&xml[at..]);
            part.bytes = kept.into_bytes();
        }
    }
    if template_link && let Some(settings) = text_of(parts, "word/settings.xml") {
        static ATTACHED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?s)<w:attachedTemplate\b[^>]*?(?:/>|>.*?</w:attachedTemplate>)").unwrap()
        });
        set_text(
            parts,
            "word/settings.xml",
            ATTACHED.replace_all(&settings, "").into_owned(),
        );
    }
    Ok(())
}

/// The places found and what went wrong with them, for one message at the end.
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) found: usize,
    unknown: Vec<String>,
    problems: Vec<String>,
    /// Places filled with nothing, by name (one in a repeated row with its list's).
    blank: Vec<String>,
}

impl Report {
    pub(crate) fn unknown(&mut self, name: &str) {
        let place = format!("{{{{{name}}}}}");
        if !self.unknown.contains(&place) {
            self.unknown.push(place);
        }
    }

    pub(crate) fn blank(&mut self, name: &str, row: Option<&str>) {
        let place = match row {
            Some(list) if name == "." || name == "this" => list.to_string(),
            Some(list) => format!("{list}.{name}"),
            None => name.to_string(),
        };
        if !self.blank.contains(&place) {
            self.blank.push(place);
        }
    }

    pub(crate) fn problem(&mut self, text: String) {
        if !self.problems.contains(&text) {
            self.problems.push(text);
        }
    }

    fn result(&self) -> Result<(), String> {
        if let Some(p) = self.problems.first() {
            return Err(p.clone());
        }
        if !self.unknown.is_empty() {
            let names = self.unknown.join(", ");
            return Err(format!("양식에 모르는 자리가 있습니다: {names}"));
        }
        if self.found == 0 {
            return Err("양식에 채울 자리가 하나도 없습니다".to_string());
        }
        Ok(())
    }
}

// ── What the places are filled from ─────────────────────────────

/// A JSON value with its objects' keys in the order they were written (`serde_json`
/// sorts them, and a table's columns came out in alphabetical order).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum J {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl<'de> serde::Deserialize<'de> for J {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = J;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<J, E> {
                Ok(J::Null)
            }
            fn visit_none<E>(self) -> Result<J, E> {
                Ok(J::Null)
            }
            fn visit_bool<E>(self, b: bool) -> Result<J, E> {
                Ok(J::Bool(b))
            }
            fn visit_i64<E>(self, n: i64) -> Result<J, E> {
                Ok(J::Num(n.to_string()))
            }
            fn visit_u64<E>(self, n: u64) -> Result<J, E> {
                Ok(J::Num(n.to_string()))
            }
            fn visit_f64<E>(self, n: f64) -> Result<J, E> {
                Ok(J::Num(n.to_string()))
            }
            fn visit_str<E>(self, s: &str) -> Result<J, E> {
                Ok(J::Str(s.to_string()))
            }
            fn visit_string<E>(self, s: String) -> Result<J, E> {
                Ok(J::Str(s))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<J, A::Error> {
                let mut items = Vec::new();
                while let Some(x) = a.next_element()? {
                    items.push(x);
                }
                Ok(J::Arr(items))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<J, A::Error> {
                let mut fields: Vec<(String, J)> = Vec::new();
                while let Some((k, v)) = a.next_entry::<String, J>()? {
                    match fields.iter_mut().find(|(key, _)| *key == k) {
                        Some(slot) => slot.1 = v,
                        None => fields.push((k, v)),
                    }
                }
                Ok(J::Obj(fields))
            }
        }
        d.deserialize_any(Visit)
    }
}

impl J {
    fn field(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// `a.b.0.c`: fields by name, list items by number (a key with dots in it as written).
    fn walk(&self, path: &str) -> Option<&J> {
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        if let Some(v) = self.field(path) {
            return Some(v);
        }
        let mut cur = self;
        for key in path.split('.').map(str::trim) {
            cur = match cur {
                J::Obj(_) => cur.field(key)?,
                J::Arr(items) => items.get(key.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(cur)
    }

    /// Strings bare, lists one item per line, objects as JSON.
    fn text(&self) -> String {
        match self {
            J::Null => String::new(),
            J::Bool(b) => b.to_string(),
            J::Num(n) | J::Str(n) => n.clone(),
            J::Arr(items) => items.iter().map(J::text).collect::<Vec<_>>().join("\n"),
            J::Obj(_) => self.json(),
        }
    }

    fn json(&self) -> String {
        match self {
            J::Null => "null".to_string(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => n.clone(),
            J::Str(s) => serde_json::to_string(s).unwrap_or_default(),
            J::Arr(items) => format!(
                "[{}]",
                items.iter().map(J::json).collect::<Vec<_>>().join(", ")
            ),
            J::Obj(fields) => format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(k, v)| format!(
                        "{}: {}",
                        serde_json::to_string(k).unwrap_or_default(),
                        v.json()
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// A list of records as a table: the keys in the order first written, a header row.
    fn records(&self) -> Option<Vec<Vec<String>>> {
        let J::Arr(items) = self else {
            return None;
        };
        if items.is_empty() || !items.iter().all(|i| matches!(i, J::Obj(_))) {
            return None;
        }
        let mut head: Vec<String> = Vec::new();
        for item in items {
            if let J::Obj(fields) = item {
                for (k, _) in fields {
                    if !head.contains(k) {
                        head.push(k.clone());
                    }
                }
            }
        }
        let mut rows = vec![head.clone()];
        for item in items {
            rows.push(
                head.iter()
                    .map(|k| item.field(k).map(J::text).unwrap_or_default())
                    .collect(),
            );
        }
        Some(rows)
    }

    fn is_record(&self) -> bool {
        match self {
            J::Obj(_) => true,
            J::Arr(items) => !items.is_empty() && items.iter().all(|i| matches!(i, J::Obj(_))),
            _ => false,
        }
    }
}

/// What a place holds.
#[derive(Clone, Debug)]
pub(crate) enum Got {
    Text(String),
    Value(J),
    Table(Vec<Vec<String>>),
}

impl Got {
    pub(crate) fn text(&self) -> String {
        match self {
            Got::Text(t) => t.clone(),
            Got::Value(v) => v.text(),
            Got::Table(rows) => rows
                .iter()
                .map(|r| r.join(" | "))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    /// Whether its words are written in Markdown: the text itself with anything but plain
    /// lines in it, a value only over several lines (`-5`, `# 3` alone are values).
    fn marked_up(&self) -> Option<String> {
        let (text, whole) = match self {
            Got::Text(t) => (t.clone(), true),
            Got::Value(J::Str(t)) => (t.clone(), false),
            _ => return None,
        };
        let marked = (whole || text.trim().contains('\n'))
            && crate::filegen::blocks(&text)
                .iter()
                .any(|b| !matches!(b, Block::Para(_)));
        marked.then_some(text)
    }

    /// The words for a place that shows no layout (a cell, a line among words, a text
    /// box): Markdown's marks off, its lists as `•` and numbers, its tables as lines.
    pub(crate) fn plain(&self) -> String {
        let clean = |t: &str| {
            t.lines()
                .map(crate::filegen::plain)
                .collect::<Vec<_>>()
                .join("\n")
        };
        match (self.marked_up(), self) {
            (Some(text), _) => laid_out(&text)
                .iter()
                .map(|p| match p {
                    Laid::Words(t) => clean(t),
                    Laid::Table(rows, _) => rows
                        .iter()
                        .map(|r| {
                            let cells: Vec<String> = r
                                .iter()
                                .map(|c| crate::filegen::cell_words(c).replace('\n', " "))
                                .collect();
                            cells.join(" | ")
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                })
                .collect::<Vec<_>>()
                .join("\n"),
            (None, Got::Text(t)) => clean(t),
            // A value is as the text has it, but for bold words.
            (None, _) => {
                let text = self.text();
                if text.contains("**") {
                    clean(&text)
                } else {
                    text
                }
            }
        }
    }

    pub(crate) fn table(&self) -> Option<Vec<Vec<String>>> {
        match self {
            Got::Table(rows) => Some(rows.clone()),
            Got::Value(v) => v.records(),
            Got::Text(_) => None,
        }
    }

    /// What a repeated row is made for: a list's items, one record, a table's rows.
    ///
    /// Every item has the fields any of them has, empty where it had none: its place took
    /// the document's own value of that name (a total in an item's price; 12-22, F6).
    pub(crate) fn items(&self) -> Option<Vec<J>> {
        match self {
            Got::Value(J::Arr(items)) => {
                let mut items = items.clone();
                let mut all: Vec<String> = Vec::new();
                let mut known = std::collections::HashSet::new();
                for item in &items {
                    if let J::Obj(fields) = item {
                        for (k, _) in fields {
                            if known.insert(k.clone()) {
                                all.push(k.clone());
                            }
                        }
                    }
                }
                for item in &mut items {
                    if let J::Obj(fields) = item
                        && fields.len() < all.len()
                    {
                        let had: std::collections::HashSet<String> =
                            fields.iter().map(|(k, _)| k.clone()).collect();
                        let missing = all.iter().filter(|k| !had.contains(*k));
                        fields.extend(missing.map(|k| (k.clone(), J::Null)));
                    }
                }
                Some(items)
            }
            Got::Value(v @ J::Obj(_)) => Some(vec![v.clone()]),
            Got::Table(rows) => {
                let (head, rest) = rows.split_first()?;
                Some(
                    rest.iter()
                        .map(|r| {
                            J::Obj(
                                // A short row's last cells are empty, as a list's missing
                                // fields are: their places took the document's own value
                                // of that name (12-23, x5).
                                head.iter()
                                    .enumerate()
                                    .map(|(i, k)| {
                                        let v = r.get(i).map(|v| J::Str(v.clone()));
                                        (k.clone(), v.unwrap_or(J::Null))
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }
}

/// A text's parts as a form takes them: lines of words (a list's with their marks, a
/// heading bold) and tables.
enum Laid {
    Words(String),
    Table(Vec<Vec<String>>, Vec<crate::node::CellAlign>),
}

fn laid_out(text: &str) -> Vec<Laid> {
    let lines: Vec<&str> = text.lines().collect();
    crate::filegen::placed(text)
        .into_iter()
        .filter_map(|p| {
            // Two to four spaces a level, as models write lists.
            let inset = "  ".repeat((p.indent / 2).min(8));
            Some(Laid::Words(match p.block {
                Block::Heading(_, t) => format!("**{}**", crate::filegen::plain(&t)),
                Block::Bullet(t) => format!("{inset}• {t}"),
                Block::Numbered(t) => format!("{inset}{t}"),
                Block::Table(rows) => return Some(Laid::Table(rows, p.aligns)),
                Block::Code(lines) => lines.join("\n"),
                // As the text breaks its lines.
                Block::Para(_) => lines[p.lines]
                    .iter()
                    .map(|l| l.trim())
                    .collect::<Vec<_>>()
                    .join("\n"),
                Block::Rule => return None,
            }))
        })
        .collect()
}

/// JSON values looked for in one text at most: each try at a `{` or `[` reads on to the
/// end of a value or to an error.
const MAX_JSON_TRIES: usize = 2_000;

/// What the places are filled from: the text being saved and the JSON values in it, in
/// order (each input's, when several are joined; fenced or among words).
pub(crate) struct Values {
    text: String,
    docs: Vec<J>,
    /// The text without its JSON values.
    prose: String,
}

impl Values {
    pub(crate) fn of(text: &str) -> Self {
        let text = text.trim().to_string();
        let mut docs = Vec::new();
        let mut prose = String::new();
        let mut from = 0;
        let mut at = 0;
        let mut tries = 0;
        while let Some(i) = text[at..].find(['{', '[']).map(|i| i + at) {
            tries += 1;
            if tries > MAX_JSON_TRIES {
                break;
            }
            let mut read = serde_json::Deserializer::from_str(&text[i..]).into_iter::<J>();
            match read.next() {
                Some(Ok(v)) if v.is_record() => {
                    at = i + read.byte_offset();
                    let v = match crate::filegen::long_numbers_as_words(&text[i..at]) {
                        std::borrow::Cow::Owned(kept) => serde_json::from_str(&kept).unwrap_or(v),
                        _ => v,
                    };
                    docs.push(v);
                    let (a, b) = with_fence(&text, i, at);
                    prose.push_str(&text[from.min(a)..a]);
                    from = b;
                }
                _ => at = i + 1,
            }
        }
        prose.push_str(&text[from..]);
        Self {
            prose: prose.trim().to_string(),
            text,
            docs,
        }
    }

    pub(crate) fn get(&self, name: &str, item: Option<&J>) -> Option<Got> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some(item) = item {
            if name == "." || name == "this" {
                return Some(Got::Value(item.clone()));
            }
            if let Some(v) = item.walk(name) {
                return Some(Got::Value(v.clone()));
            }
        }
        if name == "input" || name == "입력" {
            return Some(Got::Text(self.text.clone()));
        }
        let (head, rest) = name.split_once('.').unwrap_or((name, ""));
        if let Ok(n) = head.trim().parse::<usize>()
            && n >= 1
        {
            return match self.docs.get(n - 1) {
                Some(doc) if rest.trim().is_empty() => Some(Got::Value(doc.clone())),
                Some(doc) => doc.walk(rest).map(|v| Got::Value(v.clone())),
                None if n == 1 && rest.trim().is_empty() => Some(Got::Text(self.text.clone())),
                None => None,
            };
        }
        if let Some(v) = self.docs.iter().find_map(|d| d.walk(name)) {
            return Some(Got::Value(v.clone()));
        }
        if matches!(name, "표" | "table" | "Table") {
            if let Some(rows) = crate::filegen::first_table(&self.text) {
                return Some(Got::Table(rows));
            }
            if let Some(rows) = self.docs.iter().find_map(J::records) {
                return Some(Got::Table(rows));
            }
        }
        if matches!(name, "본문" | "body") && !self.prose.is_empty() {
            return Some(Got::Text(self.prose.clone()));
        }
        None
    }
}

/// A JSON value's place in the text with the code fence around it, if it is all there is
/// in one.
fn with_fence(text: &str, a: usize, b: usize) -> (usize, usize) {
    let before = text[..a].trim_end();
    let after = text[b..].trim_start();
    let open = before.rfind('\n').map_or(0, |i| i + 1);
    if before[open..].trim_start().starts_with("```") && after.starts_with("```") {
        (open, text.len() - after.len() + 3)
    } else {
        (a, b)
    }
}

/// The `{{…}}` places in a text: their byte ranges and names.
pub(crate) fn places(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(a) = text[at..].find("{{").map(|i| i + at) {
        let Some(len) = text[a + 2..].find("}}") else {
            break;
        };
        let b = a + 2 + len + 2;
        out.push((a, b, text[a + 2..b - 2].trim().to_string()));
        at = b;
    }
    out
}

/// A repeat mark's list name: `#items` opens, `/items` closes.
pub(crate) fn mark(name: &str) -> Option<(bool, &str)> {
    if let Some(n) = name.strip_prefix('#') {
        Some((true, n.trim()))
    } else {
        name.strip_prefix('/').map(|n| (false, n.trim()))
    }
}

pub(crate) fn stray(name: &str) -> String {
    let open = format!("{{{{#{name}}}}}");
    let close = format!("{{{{/{name}}}}}");
    format!("반복 표시 '{open}'는 표의 한 행 안에 '{close}'와 함께 써야 합니다")
}

/// What one place becomes inside a repeated row (`row`: that row's list) or elsewhere.
pub(crate) fn resolve(
    name: &str,
    values: &Values,
    item: Option<&J>,
    row: Option<&str>,
    report: &mut Report,
) -> Option<Got> {
    report.found += 1;
    if let Some((_, list)) = mark(name) {
        if row == Some(list) {
            return Some(Got::Text(String::new()));
        }
        // Its row was left as it is for want of the list: that is what is said, not that
        // the mark is misplaced.
        if !report.unknown.contains(&format!("{{{{{list}}}}}")) {
            report.problem(stray(list));
        }
        return None;
    }
    match values.get(name, item) {
        Some(got) => {
            if got.text().trim().is_empty() {
                report.blank(name, row);
            }
            Some(got)
        }
        None => {
            report.unknown(name);
            None
        }
    }
}

// ── Word ────────────────────────────────────────────────────────

/// A tag: closing, its prefixed name, self-closing.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<(/?)([A-Za-z_][\w.-]*:)?([A-Za-z_][\w.-]*)(?:[^>"']|"[^"]*"|'[^']*')*?(/?)>"#)
        .unwrap()
});

fn is_word_text_part(name: &str) -> bool {
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^word/(document|header\d*|footer\d*|footnotes|endnotes|comments)\.xml$")
            .unwrap()
    });
    PART.is_match(name)
}

/// How a kind of part writes its words: the elements of a paragraph, a run, its look and
/// its text.
pub(crate) struct Dialect {
    para: &'static str,
    run: &'static str,
    look: &'static str,
    text: &'static str,
}

const WORD: Dialect = Dialect {
    para: "w:p",
    run: "w:r",
    look: "w:rPr",
    text: "w:t",
};

/// Text boxes, chart titles and SmartArt, in Word and Excel.
pub(crate) const DRAWN: Dialect = Dialect {
    para: "a:p",
    run: "a:r",
    look: "a:rPr",
    text: "a:t",
};

/// Excel's notes.
pub(crate) const NOTES: Dialect = Dialect {
    para: "text",
    run: "r",
    look: "rPr",
    text: "t",
};

impl Dialect {
    fn is_word(&self) -> bool {
        self.para == WORD.para
    }

    fn open_text(&self) -> String {
        // Drawn text keeps its spaces, and has no attribute for it.
        if self.para == DRAWN.para {
            "<a:t>".to_string()
        } else {
            format!("<{} xml:space=\"preserve\">", self.text)
        }
    }

    /// A line break inside an open text element of a run looking like `look`.
    fn line_break(&self, look: &str) -> String {
        if self.is_word() {
            "</w:t><w:br/><w:t xml:space=\"preserve\">".to_string()
        } else if self.para == DRAWN.para {
            format!("</a:t></a:r><a:br>{look}</a:br><a:r>{look}<a:t>")
        } else {
            "\n".to_string()
        }
    }
}

/// `{` in a value put into a repeated row, until the whole part is filled: a value with
/// `{{…}}` in it was taken for a place of the form's.
const HELD: &str = "\u{FDD0}";

fn fill_word(
    parts: &mut [Part],
    values: &Values,
    ink: &crate::reportview::Ink,
    report: &mut Report,
) {
    for part in parts.iter_mut() {
        let drawn = crate::formsheet::drawn_words(&part.name);
        if !drawn && !is_word_text_part(&part.name) {
            continue;
        }
        let xml = String::from_utf8_lossy(&part.bytes).into_owned();
        if !xml.contains('{') {
            continue;
        }
        let filled = if drawn {
            fill_runs(&xml, &DRAWN, values, None, None, ink, report)
        } else {
            let rows = repeat_rows(&xml, values, ink, report);
            fill_runs(&rows, &WORD, values, None, None, ink, report).replace(HELD, "{")
        };
        if filled != xml {
            part.bytes = filled.into_bytes();
        }
    }
    if let Some(types) = text_of(parts, "[Content_Types].xml") {
        set_text(
            parts,
            "[Content_Types].xml",
            types.replace(
                "wordprocessingml.template.main+xml",
                "wordprocessingml.document.main+xml",
            ),
        );
    }
}

/// A text element in a run: where its open tag and its words are, and the run's look.
struct Slot {
    open: usize,
    body: (usize, usize),
    run: Option<usize>,
}

struct Para {
    start: usize,
    slots: Vec<usize>,
    /// Where the table cell or the text box around it starts.
    inside: Option<usize>,
}

/// The paragraphs of a Word part, their text elements, and each run's `w:rPr`.
struct WordText {
    paras: Vec<Para>,
    slots: Vec<Slot>,
    looks: Vec<String>,
    rows: Vec<(usize, usize)>,
}

fn word_text(xml: &str, d: &Dialect) -> WordText {
    let mut out = WordText {
        paras: Vec::new(),
        slots: Vec::new(),
        looks: Vec::new(),
        rows: Vec::new(),
    };
    // Open elements: (prefixed name, where it starts, the paragraph or run it is).
    let mut stack: Vec<(String, usize, usize)> = Vec::new();
    let mut look_from: Option<(usize, usize)> = None;
    let mut skip_to = 0;
    for tag in TAG.captures_iter(xml) {
        let whole = tag.get(0).expect("the whole match");
        if whole.start() < skip_to {
            continue;
        }
        let closing = &tag[1] == "/";
        let empty = &tag[4] == "/";
        let name = format!("{}{}", tag.get(2).map_or("", |m| m.as_str()), &tag[3]);
        if closing {
            if let Some(i) = stack.iter().rposition(|(n, _, _)| *n == name) {
                let start = stack[i].1;
                stack.truncate(i);
                match name.as_str() {
                    "w:tr" => out.rows.push((start, whole.end())),
                    n if n == d.look => {
                        if let Some((run, from)) = look_from.take() {
                            out.looks[run] = xml[from..whole.end()].to_string();
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        if empty {
            if name == d.look
                && let Some((n, _, run)) = stack.last()
                && n == d.run
            {
                out.looks[*run] = whole.as_str().to_string();
            }
            continue;
        }
        let id = match name.as_str() {
            n if n == d.para => {
                out.paras.push(Para {
                    start: whole.start(),
                    slots: Vec::new(),
                    inside: stack
                        .iter()
                        .rev()
                        .find(|(n, _, _)| n == "w:tc" || n == "w:txbxContent")
                        .map(|s| s.1),
                });
                out.paras.len() - 1
            }
            n if n == d.run => {
                out.looks.push(String::new());
                out.looks.len() - 1
            }
            n if n == d.look => {
                if let Some((n, _, run)) = stack.last()
                    && n == d.run
                {
                    look_from = Some((*run, whole.start()));
                }
                0
            }
            n if n == d.text => {
                let close = format!("</{}>", d.text);
                let Some(len) = xml[whole.end()..].find(&close) else {
                    continue;
                };
                let body = (whole.end(), whole.end() + len);
                let para = stack
                    .iter()
                    .rev()
                    .find(|(n, _, _)| n == d.para)
                    .map(|s| s.2);
                let run = stack.iter().rev().find(|(n, _, _)| n == d.run).map(|s| s.2);
                if let Some(para) = para {
                    out.slots.push(Slot {
                        open: whole.start(),
                        body,
                        run,
                    });
                    let i = out.slots.len() - 1;
                    out.paras[para].slots.push(i);
                }
                // The words are text, not tags; the closing tag is skipped with them.
                skip_to = body.1 + close.len();
                continue;
            }
            _ => 0,
        };
        stack.push((name, whole.start(), id));
    }
    out
}

/// The words of the text elements in `range`.
fn words_in(xml: &str, text: &WordText, range: (usize, usize)) -> String {
    text.slots
        .iter()
        .filter(|s| s.open >= range.0 && s.body.1 <= range.1)
        .map(|s| crate::officeread::unescape(&xml[s.body.0..s.body.1]))
        .collect()
}

static OPEN_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*#\s*([^{}]+?)\s*\}\}").unwrap());

/// The table rows with a `{{#list}}`, in order; the innermost ones: a row of a table inside
/// a marked row's cell is its own.
fn marked_rows(xml: &str, text: &WordText) -> Vec<(usize, usize)> {
    let marked: Vec<(usize, usize)> = text
        .rows
        .iter()
        .copied()
        .filter(|r| OPEN_MARK.is_match(&words_in(xml, text, *r)))
        .collect();
    let mut rows: Vec<(usize, usize)> = marked
        .iter()
        .copied()
        .filter(|r| !marked.iter().any(|o| o != r && o.0 >= r.0 && o.1 <= r.1))
        .collect();
    rows.sort();
    rows
}

/// Table rows holding `{{#list}}` … `{{/list}}`, each made once per item of the list (none
/// for an empty one), the item's fields filled in.
fn repeat_rows(
    xml: &str,
    values: &Values,
    ink: &crate::reportview::Ink,
    report: &mut Report,
) -> String {
    let text = word_text(xml, &WORD);
    let rows = marked_rows(xml, &text);
    let mut out = xml.to_string();
    for (start, end) in rows.into_iter().rev() {
        let words = words_in(xml, &text, (start, end));
        let Some(list) = OPEN_MARK.captures(&words).map(|c| c[1].trim().to_string()) else {
            continue;
        };
        let closed = places(&words)
            .iter()
            .any(|(_, _, n)| mark(n) == Some((false, list.as_str())));
        if !closed {
            report.problem(stray(&list));
            continue;
        }
        let items = match values.get(&list, None) {
            Some(got) => got.items().unwrap_or_else(|| vec![J::Str(got.text())]),
            None => {
                report.unknown(&list);
                continue;
            }
        };
        let row = &xml[start..end];
        let made: String = items
            .iter()
            .map(|item| fill_runs(row, &WORD, values, Some(item), Some(&list), ink, report))
            .collect::<String>()
            .replace('{', HELD);
        if items.is_empty() {
            report.blank(&list, None);
            // Its places are counted: the row was there to be filled.
            report.found += 1;
        }
        out.replace_range(start..end, &made);
    }
    out
}

/// The paragraphs' places filled in. A place split over runs (Word splits words where the
/// spelling check, a change of look or the typing order fell) is found in the paragraph's
/// joined words; its value goes in the run where it starts, keeping that run's look, and
/// the rest of it is taken out of the runs after. A paragraph that is only a place holding
/// a table gets a Word table before it, one holding a text written in Markdown its parts
/// in the paragraph's own look.
pub(crate) fn fill_runs(
    xml: &str,
    d: &Dialect,
    values: &Values,
    item: Option<&J>,
    row: Option<&str>,
    ink: &crate::reportview::Ink,
    report: &mut Report,
) -> String {
    if !xml.contains('{') {
        return xml.to_string();
    }
    let text = word_text(xml, d);
    // (start, end, new text)
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for para in &text.paras {
        if para.slots.is_empty() {
            continue;
        }
        let mut joined = String::new();
        let mut spans = Vec::new();
        for &s in &para.slots {
            let slot = &text.slots[s];
            let start = joined.len();
            joined.push_str(&crate::officeread::unescape(&xml[slot.body.0..slot.body.1]));
            spans.push((s, start, joined.len()));
        }
        let found = places(&joined);
        if found.is_empty() {
            continue;
        }
        let mut filled: Vec<(usize, usize, String)> = Vec::new();
        let whole = found.len() == 1 && joined.trim() == &joined[found[0].0..found[0].1];
        for (a, b, name) in &found {
            let Some(got) = resolve(name, values, item, row, report) else {
                filled.push((*a, *b, String::new()));
                continue;
            };
            let laid = if !whole || !d.is_word() || mark(name).is_some() {
                None
            } else if let Some(rows) = got.table() {
                Some(vec![Laid::Table(rows, Vec::new())])
            } else {
                got.marked_up().map(|t| laid_out(&t))
            };
            let Some(mut laid) = laid else {
                // Its bold words stay bold where a run can be.
                let value = match &got {
                    Got::Value(v) if d.is_word() && got.marked_up().is_none() => v.text(),
                    Got::Text(t) if d.is_word() && got.marked_up().is_none() => inline(t),
                    _ => got.plain(),
                };
                filled.push((*a, *b, value));
                continue;
            };
            // The last words go in the form's own paragraph; the rest before it.
            let last = match laid.pop() {
                Some(Laid::Words(t)) => inline(&t),
                Some(table) => {
                    laid.push(table);
                    String::new()
                }
                None => String::new(),
            };
            let look = para
                .slots
                .first()
                .and_then(|s| text.slots[*s].run)
                .map_or("", |r| text.looks[r].as_str());
            let shape = paragraph_shape(&xml[para.start..]);
            let width = room(xml, para);
            let before: String = laid
                .iter()
                .map(|p| match p {
                    Laid::Words(t) => format!(
                        "<w:p>{shape}<w:r>{look}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                        value_xml(&inline(t), look, d)
                    ),
                    Laid::Table(rows, aligns) => {
                        crate::reportview::word_table(rows, aligns, ink, width, true)
                    }
                })
                .collect();
            edits.push((para.start, para.start, before));
            filled.push((*a, *b, last));
        }
        for (s, s0, s1) in spans {
            if !filled.iter().any(|(a, b, _)| *a < s1 && *b > s0) {
                continue;
            }
            let slot = &text.slots[s];
            let look = slot.run.map(|r| text.looks[r].as_str()).unwrap_or("");
            let mut body = d.open_text();
            let mut p = s0;
            for (a, b, value) in &filled {
                if *b <= s0 || *a >= s1 {
                    continue;
                }
                if *a > p {
                    body.push_str(&crate::filegen::xml(&joined[p..*a]));
                }
                if *a >= s0 {
                    body.push_str(&value_xml(value, look, d));
                }
                p = p.max((*b).min(s1));
            }
            if p < s1 {
                body.push_str(&crate::filegen::xml(&joined[p..s1]));
            }
            edits.push((slot.open, slot.body.1, body));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
    let mut out = xml.to_string();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    out
}

/// Lines with their links as words and addresses and their code marks off; `**` stays.
fn inline(text: &str) -> String {
    text.lines()
        .map(|l| {
            crate::filegen::runs(l)
                .into_iter()
                .map(|(t, bold)| if bold { format!("**{t}**") } else { t })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A paragraph's `w:pPr`, for others like it: not its section's end, nor its tracked
/// change.
fn paragraph_shape(para: &str) -> String {
    static SHAPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)^<w:p\b[^>]*>\s*(<w:pPr>.*?</w:pPr>)").unwrap());
    static OWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)<w:sectPr\b.*?</w:sectPr>|<w:sectPr\b[^>]*/>|<w:pPrChange\b.*?</w:pPrChange>",
        )
        .unwrap()
    });
    let para = &para[..para.find("</w:p>").unwrap_or(para.len())];
    SHAPE
        .captures(&OWN.replace_all(para, ""))
        .map_or(String::new(), |c| c[1].to_string())
}

/// How wide a table before a paragraph may be, in twips: its cell, its text box, or the
/// page between its margins.
fn room(xml: &str, para: &Para) -> u32 {
    static CELL_W: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<w:tcW\b[^>]*>").unwrap());
    static BOX_W: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<wp:extent\b[^>]*>").unwrap());
    static PAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<w:pgSz\b[^>]*>").unwrap());
    static MARGIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<w:pgMar\b[^>]*>").unwrap());
    let read = |tag: &str, name: &str| -> Option<u32> {
        crate::officeread::attr(tag, name).and_then(|v| v.parse().ok())
    };
    let known = if let Some(start) = para.inside {
        if xml[start..].starts_with("<w:tc") {
            CELL_W
                .find(&xml[start..para.start])
                .filter(|t| crate::officeread::attr(t.as_str(), "type") == Some("dxa"))
                .and_then(|t| read(t.as_str(), "w"))
        } else {
            // 635 EMU a twip.
            BOX_W
                .find_iter(&xml[..start])
                .last()
                .and_then(|t| read(t.as_str(), "cx"))
                .map(|w| w / 635)
        }
        .map(|w| w.saturating_sub(216))
    } else {
        // The section the paragraph is in ends at the next page size.
        let rest = &xml[para.start..];
        PAGE.find(rest).zip(MARGIN.find(rest)).and_then(|(p, m)| {
            let (p, m) = (p.as_str(), m.as_str());
            read(p, "w")?.checked_sub(read(m, "left")? + read(m, "right")?)
        })
    };
    known
        .filter(|w| (600..=30_000).contains(w))
        .unwrap_or(crate::reportview::DOC_W)
}

/// A value inside an open text element: its line breaks as the part has them, its
/// `**bold**` words in a bold run of the same look.
fn value_xml(value: &str, look: &str, d: &Dialect) -> String {
    let mut out = String::new();
    for (i, line) in value.lines().enumerate() {
        if i > 0 {
            out.push_str(&d.line_break(look));
        }
        if !d.is_word() || !line.contains("**") {
            out.push_str(&crate::filegen::xml(line));
            continue;
        }
        for (words, bold) in crate::filegen::runs(line) {
            if bold {
                out.push_str(&format!(
                    "</w:t></w:r><w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r><w:r>{look}<w:t xml:space=\"preserve\">",
                    bolder(look),
                    crate::filegen::xml(&words)
                ));
            } else {
                out.push_str(&crate::filegen::xml(&words));
            }
        }
    }
    out
}

/// A run's look made bold: `w:b` where the schema has it, after the style and the fonts.
fn bolder(look: &str) -> String {
    static BOLD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<w:b\b[^>]*/>|<w:b\b[^>]*>\s*</w:b>").unwrap());
    if look.is_empty() {
        return "<w:rPr><w:b/></w:rPr>".to_string();
    }
    let look = BOLD.replace_all(look, "").into_owned();
    let Some(open_end) = look.find('>').map(|i| i + 1) else {
        return "<w:rPr><w:b/></w:rPr>".to_string();
    };
    let mut at = open_end;
    for before in ["<w:rStyle", "<w:rFonts"] {
        if look[at..].starts_with(before)
            && let Some(end) = look[at..].find("/>")
        {
            at += end + 2;
        }
    }
    format!("{}<w:b/>{}", &look[..at], &look[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design() -> Design {
        Design::plain()
    }

    /// Every tag closed in order, no stray `<` or `>` between tags.
    fn well_formed(xml: &str) -> Result<(), String> {
        static TAG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"<(/?)([A-Za-z_][\w:.-]*)((?:\s+[\w:.-]+="[^"<]*")*)\s*(/?)>"#).unwrap()
        });
        let body = xml.split_once("?>").map_or(xml, |(_, b)| b);
        let mut open: Vec<String> = Vec::new();
        let mut at = 0;
        for tag in TAG.captures_iter(body) {
            let whole = tag.get(0).unwrap();
            if body[at..whole.start()].contains(['<', '>']) {
                return Err(body[at..whole.end()].to_string());
            }
            at = whole.end();
            if &tag[1] == "/" {
                if open.pop().as_deref() != Some(&tag[2]) {
                    return Err(format!("</{}> at {}", &tag[2], whole.start()));
                }
            } else if &tag[4] != "/" {
                open.push(tag[2].to_string());
            }
        }
        if open.is_empty() {
            Ok(())
        } else {
            Err(format!("open: {open:?}"))
        }
    }

    fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in parts {
            out.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(body.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn part(bytes: &[u8], name: &str) -> Option<String> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut f = zip.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        Some(s)
    }

    const TYPES_DOC: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"/></Types>"#;

    fn word_form(body: &str) -> Vec<u8> {
        let doc = format!(
            r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
        );
        zipped(&[
            ("[Content_Types].xml", TYPES_DOC),
            ("word/document.xml", &doc),
            ("word/media/logo.png", "PNG-BYTES"),
        ])
    }

    fn doc_of(bytes: &[u8]) -> String {
        part(bytes, "word/document.xml").unwrap()
    }

    /// Word splits `{{고객명}}` over runs (here over three, one of them bold): the place is
    /// found in the joined words and filled in the first run, keeping its look; the logo
    /// and the rest of the package come through, and a template becomes a document.
    #[test]
    fn a_place_split_over_runs_is_filled_in_its_first_run() {
        let form = word_form(
            r#"<w:p><w:r><w:rPr><w:sz w:val="28"/></w:rPr><w:t>고객: {{고</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/></w:rPr><w:t>객</w:t></w:r><w:r><w:t>명}} 님 &amp; {{금액}}원</w:t></w:r></w:p>"#,
        );
        let text = "```json\n{\"고객명\": \"한빛 <상사>\", \"금액\": \"4,500\"}\n```";
        let out = fill("견적.dotx", &form, text, &design()).unwrap();
        let doc = doc_of(&out);
        assert!(
            doc.contains(r#"<w:rPr><w:sz w:val="28"/></w:rPr><w:t xml:space="preserve">고객: 한빛 &lt;상사&gt;</w:t>"#),
            "{doc}"
        );
        assert!(
            doc.contains(r#"<w:rPr><w:b/></w:rPr><w:t xml:space="preserve"></w:t>"#),
            "{doc}"
        );
        assert!(
            doc.contains(r#"<w:t xml:space="preserve"> 님 &amp; 4,500원</w:t>"#),
            "{doc}"
        );
        assert!(!doc.contains("{{"), "{doc}");
        assert_eq!(part(&out, "word/media/logo.png").unwrap(), "PNG-BYTES");
        let types = part(&out, "[Content_Types].xml").unwrap();
        assert!(
            types.contains("wordprocessingml.document.main+xml"),
            "{types}"
        );
        // The form is a well-formed document still.
        assert!(well_formed(&doc).is_ok(), "{doc}");
    }

    /// Line breaks become Word breaks, `**bold**` a bold run of the same look, and a
    /// paragraph that is only a place holding a table gets a Word table before it.
    #[test]
    fn breaks_bold_words_and_tables_go_in_as_word_has_them() {
        let form = word_form(
            r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="X"/><w:sz w:val="20"/></w:rPr><w:t>{{메모}}</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>{{표}}</w:t></w:r></w:p>"#,
        );
        let text =
            "{\"메모\": \"첫 줄\\n**중요** 둘째\"}\n\n| 품목 | 수량 |\n|---|---|\n| 라떼 | 2 |";
        let doc = doc_of(&fill("a.docx", &form, text, &design()).unwrap());
        assert!(
            doc.contains("첫 줄</w:t><w:br/><w:t xml:space=\"preserve\">"),
            "{doc}"
        );
        assert!(
            doc.contains(r#"<w:r><w:rPr><w:rFonts w:ascii="X"/><w:b/><w:sz w:val="20"/></w:rPr><w:t xml:space="preserve">중요</w:t></w:r>"#),
            "{doc}"
        );
        let table = doc.find("<w:tbl>").expect("a table");
        let para = doc.find(r#"<w:p><w:pPr><w:jc w:val="center"/>"#).unwrap();
        assert!(
            table < para,
            "the table goes before the paragraph, which stays"
        );
        assert!(doc.contains("라떼"), "{doc}");
        assert!(well_formed(&doc).is_ok(), "{doc}");
    }

    /// A row with `{{#items}}` … `{{/items}}` is made once per item, its fields filled; an
    /// empty list takes the row out.
    #[test]
    fn a_marked_row_is_made_for_each_item() {
        let row = r#"<w:tr><w:tc><w:p><w:r><w:t>{{#항목}}{{품목}}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{{수량}}{{/항목}}</w:t></w:r></w:p></w:tc></w:tr>"#;
        let form = word_form(&format!(
            r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>품목</w:t></w:r></w:p></w:tc></w:tr>{row}</w:tbl><w:p><w:r><w:t>{{{{고객}}}}</w:t></w:r></w:p>"#
        ));
        let text = r#"{"고객": "한빛", "항목": [{"품목": "라떼", "수량": 2}, {"품목": "모카", "수량": 1}]}"#;
        let doc = doc_of(&fill("a.docx", &form, text, &design()).unwrap());
        assert_eq!(doc.matches("<w:tr>").count(), 3, "{doc}");
        let (latte, mocha) = (doc.find("라떼").unwrap(), doc.find("모카").unwrap());
        assert!(latte < mocha, "{doc}");
        assert!(doc.contains(">2<") && doc.contains(">1<"), "{doc}");
        assert!(doc.contains("한빛"));
        let none = r#"{"고객": "한빛", "항목": []}"#;
        let doc = doc_of(&fill("a.docx", &form, none, &design()).unwrap());
        assert_eq!(doc.matches("<w:tr>").count(), 1, "{doc}");
        // A mark outside a table row, or not closed in it, is an error.
        let loose = word_form(r#"<w:p><w:r><w:t>{{#항목}}{{품목}}</w:t></w:r></w:p>"#);
        let err = fill("a.docx", &loose, text, &design()).unwrap_err();
        assert!(
            err.contains("{{#항목}}") && err.contains("{{/항목}}"),
            "{err}"
        );
    }

    /// A place the text cannot fill is an error naming it; a form with no places too.
    #[test]
    fn unknown_places_are_errors_not_blanks() {
        let form =
            word_form(r#"<w:p><w:r><w:t>{{고객명}} {{없는값}} {{1.금액}}</w:t></w:r></w:p>"#);
        let err = fill(
            "a.docx",
            &form,
            r#"{"고객명": "한빛", "금액": 3}"#,
            &design(),
        )
        .unwrap_err();
        assert!(
            err.contains("{{없는값}}") && !err.contains("고객명"),
            "{err}"
        );
        let plain = word_form(r#"<w:p><w:r><w:t>양식</w:t></w:r></w:p>"#);
        let err = fill("a.docx", &plain, "x", &design()).unwrap_err();
        assert!(err.contains("자리가 하나도 없습니다"), "{err}");
        // Names as the template node has them: the whole text, a numbered value's field.
        let form =
            word_form(r#"<w:p><w:r><w:t>[{{input}}] {{2.이름}} {{1.이름}}</w:t></w:r></w:p>"#);
        let doc = doc_of(
            &fill(
                "a.docx",
                &form,
                "{\"이름\": \"가\"}\n\n{\"이름\": \"나\"}",
                &design(),
            )
            .unwrap(),
        );
        assert!(doc.contains("나 가</w:t>"), "{doc}");
    }

    /// Macros, links Word follows when the file opens, and forms on network paths are
    /// refused; the link to the template on this PC Word writes is taken out.
    #[test]
    fn unsafe_forms_are_refused() {
        for name in ["a.docm", "a.xlsm", "a.dotm", "a.xltm"] {
            assert!(refusal(name).unwrap().contains("매크로"), "{name}");
        }
        assert!(
            refusal(r"\\server\share\form.docx")
                .unwrap()
                .contains("네트워크")
        );
        assert!(refusal("//server/form.docx").is_some());
        assert!(refusal("a.pdf").is_some());
        assert!(refusal(r"C:\forms\a.dotx").is_none());
        let doc = r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>{{input}}</w:t></w:r></w:p></w:body></w:document>"#;
        let with_vba = zipped(&[
            ("[Content_Types].xml", TYPES_DOC),
            ("word/document.xml", doc),
            ("word/vbaProject.bin", "x"),
        ]);
        assert!(
            fill("a.docx", &with_vba, "x", &design())
                .unwrap_err()
                .contains("매크로")
        );
        let rels = |target: &str, kind: &str| {
            format!(
                r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}" TargetMode="External"/></Relationships>"#
            )
        };
        let linked = zipped(&[
            ("[Content_Types].xml", TYPES_DOC),
            ("word/document.xml", doc),
            (
                "word/_rels/document.xml.rels",
                &rels("file://///server/pic.png", "image"),
            ),
        ]);
        let err = fill("a.docx", &linked, "x", &design()).unwrap_err();
        assert!(err.contains("바깥 연결") && err.contains("server"), "{err}");
        let site = zipped(&[
            ("[Content_Types].xml", TYPES_DOC),
            ("word/document.xml", doc),
            (
                "word/_rels/document.xml.rels",
                &rels("https://example.com", "hyperlink"),
            ),
            (
                "word/settings.xml",
                r#"<w:settings xmlns:w="w"><w:attachedTemplate r:id="rId9"/><w:zoom/></w:settings>"#,
            ),
            (
                "word/_rels/settings.xml.rels",
                &rels(r"\\server\Normal.dotm", "attachedTemplate"),
            ),
        ]);
        let out = fill("a.docx", &site, "x", &design()).unwrap();
        assert!(
            part(&out, "word/_rels/document.xml.rels")
                .unwrap()
                .contains("example.com")
        );
        let settings = part(&out, "word/settings.xml").unwrap();
        assert!(
            !settings.contains("attachedTemplate") && settings.contains("<w:zoom/>"),
            "{settings}"
        );
        assert!(
            !part(&out, "word/_rels/settings.xml.rels")
                .unwrap()
                .contains("server")
        );
        let book = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/connections.xml", "<connections/>"),
        ]);
        assert!(
            fill("a.xlsx", &book, "x", &design())
                .unwrap_err()
                .contains("데이터 연결")
        );
    }

    const STYLES: &str = r##"<styleSheet><numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0&quot;원&quot;"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="14"/><xf numFmtId="10"/></cellXfs></styleSheet>"##;

    fn excel_form(rows: &str) -> Vec<u8> {
        let sheet = format!(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:D3"/><sheetData>{rows}</sheetData><mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells></worksheet>"#
        );
        zipped(&[
            (
                "[Content_Types].xml",
                r#"<Types><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml"/><Override PartName="/xl/calcChain.xml" ContentType="x"/></Types>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="견적" sheetId="1" r:id="rId1"/></sheets><calcPr calcId="191029"/></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Type="calcChain" Target="calcChain.xml"/></Relationships>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<sst count="5" uniqueCount="4"><si><t>{{고객}} 귀하</t></si><si><r><t>{{#항목}}{{</t></r><r><t>품목}}</t></r></si><si><t>{{수량}}</t></si><si><t>{{단가}}{{/항목}}</t></si><si><t>합계</t></si></sst>"#,
            ),
            ("xl/styles.xml", STYLES),
            ("xl/calcChain.xml", "<calcChain/>"),
            ("xl/worksheets/sheet1.xml", &sheet),
        ])
    }

    /// Places in shared strings are filled in the cell (other cells naming the same
    /// string keep it); amounts go in as numbers under the form's own format; a marked row
    /// is made for each item over the empty rows below it, its formula moved with it; the
    /// form's totals are worked out again when the file opens.
    #[test]
    fn an_excel_form_is_filled_over_its_empty_rows() {
        let form = excel_form(
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c></row><row r="3" spans="1:4"><c r="A3" t="s"><v>1</v></c><c r="B3" t="s"><v>2</v></c><c r="C3" s="1" t="s"><v>3</v></c><c r="D3" s="1"><f>B3*C3</f><v>0</v></c></row><row r="5"><c r="D5" s="1"><f>B5*C5</f></c></row><row r="7"><c r="A7" t="s"><v>4</v></c><c r="D7" s="1"><f>SUM(D3:D6)</f></c></row>"#,
        );
        let text = r#"{"고객": "한빛상사", "항목": [{"품목": "라떼", "수량": 2, "단가": "4,500"}, {"품목": "모카", "수량": 1, "단가": "5,000원"}, {"품목": "티", "수량": 3, "단가": "3000"}]}"#;
        let out = fill("견적.xltx", &form, text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(
                r#"<c r="A1" t="inlineStr"><is><t xml:space="preserve">한빛상사 귀하</t></is></c>"#
            ),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="C3" s="1"><v>4500</v></c>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="C4" s="1"><v>5000</v></c>"#),
            "{sheet}"
        );
        assert!(sheet.contains(r#"<c r="B5"><v>3</v></c>"#), "{sheet}");
        assert!(
            sheet.contains(r#"<c r="D4" s="1"><f>B4*C4</f><v>5000</v></c>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="D5" s="1"><f>B5*C5</f><v>9000</v></c>"#),
            "row 5's own formula kept"
        );
        assert!(
            sheet.contains(r#"<c r="D7" s="1"><f>SUM(D3:D6)</f><v>23000</v></c>"#),
            "{sheet}"
        );
        assert!(sheet.contains("<mergeCell ref=\"A1:B1\"/>"));
        assert!(!sheet.contains("spans="), "{sheet}");
        assert!(sheet.contains(r#"<dimension ref="A1:D7"/>"#), "{sheet}");
        assert!(part(&out, "xl/calcChain.xml").is_none());
        assert!(
            part(&out, "xl/workbook.xml")
                .unwrap()
                .contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#)
        );
        let types = part(&out, "[Content_Types].xml").unwrap();
        assert!(
            !types.contains("calcChain") && types.contains("spreadsheetml.sheet.main+xml"),
            "{types}"
        );
        assert!(
            !part(&out, "xl/_rels/workbook.xml.rels")
                .unwrap()
                .contains("calcChain")
        );
        assert!(
            !part(&out, "xl/sharedStrings.xml")
                .unwrap()
                .contains(" count=")
        );
        // The workbook reads back as filled.
        let back = crate::attach::excel_sheets(&out).unwrap();
        let latte = back[0]
            .2
            .iter()
            .find(|r| r[0] == "라떼")
            .expect("the first item's row");
        assert_eq!(latte[..3], ["라떼", "2", "4,500원"], "{:?}", back[0].2);
        assert_eq!(
            back[0].2.last().unwrap()[3],
            "23,000원",
            "the total is in the file"
        );
    }

    fn items(n: usize) -> String {
        let items: Vec<String> = (1..=n)
            .map(|i| format!(r#"{{"품목": "p{i}", "수량": {i}, "단가": "1,000"}}"#))
            .collect();
        format!(
            r#"{{"고객": "a", "제목": "2026 견적", "항목": [{}]}}"#,
            items.join(", ")
        )
    }

    /// More items than the form has empty rows: rows are put in, as many as are wanted,
    /// and the total below, with every reference to it, moves; a total over the items'
    /// row takes in all of them. (It was refused: "빈 행이 모자랍니다".)
    #[test]
    fn rows_are_put_in_where_a_form_has_too_few() {
        let row3 = r#"<row r="3" ht="30" customHeight="1"><c r="A3" s="1" t="s"><v>1</v></c><c r="B3" t="s"><v>2</v></c><c r="C3" s="1" t="s"><v>3</v></c><c r="D3" s="1"><f>B3*C3</f><v>0</v></c><c r="E3"><f>D3/SUM($D$3:$D$3)</f></c></row>"#;
        // One row, its total right under it: how forms are mostly made.
        let form = excel_form(&format!(
            r#"{row3}<row r="4"><c r="A4" t="s"><v>4</v></c><c r="D4" s="1"><f>SUM(D3)</f><v>0</v></c></row><row r="5"><c r="D5" s="1"><f>ROUND(D4*10%,0)</f><v>0</v></c></row>"#
        ));
        let out = fill("a.xlsx", &form, &items(4), &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(well_formed(&sheet).is_ok(), "{sheet}");
        for want in [
            r#"<c r="D3" s="1"><f>B3*C3</f><v>1000</v></c>"#,
            r#"<c r="E3"><f>D3/SUM($D$3:$D$6)</f><v>0.1</v></c>"#,
            r#"<c r="C6" s="1"><v>1000</v></c><c r="D6" s="1"><f>B6*C6</f><v>4000</v></c>"#,
            r#"<c r="E6"><f>D6/SUM($D$3:$D$6)</f><v>0.4</v></c>"#,
            r#"<c r="D7" s="1"><f>SUM(D3:D6)</f><v>10000</v></c>"#,
            r#"<c r="D8" s="1"><f>ROUND(D7*10%,0)</f><v>1000</v></c>"#,
            r#"<row r="6" ht="30" customHeight="1">"#,
            r#"<dimension ref="A3:E8"/>"#,
        ] {
            assert!(sheet.contains(want), "{want}\n{sheet}");
        }
        // Two empty rows with the form's own formulas and look: used, and two more put in.
        let own = |r: u32| {
            format!(
                r#"<row r="{r}"><c r="A{r}" s="1"/><c r="D{r}" s="3"><f>B{r}*C{r}</f><v>0</v></c></row>"#
            )
        };
        let form = excel_form(&format!(
            r#"{row3}{}{}<row r="6"><c r="D6" s="1"><f>SUM(D3:D5)</f><v>0</v></c></row>"#,
            own(4),
            own(5)
        ));
        let out = fill("a.xlsx", &form, &items(5), &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(r#"<c r="D8" s="1"><f>SUM(D3:D7)</f><v>15000</v></c>"#),
            "a total with no words on its row is no empty row: {sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="D7" s="3"><f>B7*C7</f><v>5000</v></c>"#),
            "{sheet}"
        );
        // Enough empty rows, but a total short of them.
        let form = excel_form(&format!(
            r#"{row3}<row r="9"><c r="D9" s="1"><f>SUM(D3:D4)</f><v>0</v></c></row>"#
        ));
        let out = fill("a.xlsx", &form, &items(3), &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(r#"<c r="D9" s="1"><f>SUM(D3:D5)</f><v>6000</v></c>"#),
            "{sheet}"
        );
        // A formula kept once for a whole column (Excel writes them so) goes on in each row.
        let form = excel_form(
            r#"<row r="3"><c r="A3" t="s"><v>1</v></c><c r="B3" t="s"><v>2</v></c><c r="C3" s="1" t="s"><v>3</v></c><c r="D3"><f t="shared" ref="D3:D4" si="0">B3*C3</f><v>0</v></c></row><row r="4"><c r="D4"><f t="shared" si="0"/><v>0</v></c></row><row r="5"><c r="D5"><f>SUM(D3:D4)</f><v>0</v></c></row>"#,
        );
        let out = fill("a.xlsx", &form, &items(3), &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(!sheet.contains("shared"), "{sheet}");
        for want in [
            r#"<c r="D4"><f>B4*C4</f><v>2000</v></c>"#,
            r#"<c r="D5"><f>B5*C5</f><v>3000</v></c>"#,
            r#"<c r="D6"><f>SUM(D3:D5)</f><v>6000</v></c>"#,
        ] {
            assert!(sheet.contains(want), "{want}\n{sheet}");
        }
    }

    /// Everything in the workbook that names a row under the items moves with it: another
    /// sheet's formulas, names, the print area, rules, choices, links, frozen rows, page
    /// breaks, tables, notes and their boxes, pictures, charts.
    #[test]
    fn what_names_a_moved_row_moves_with_it() {
        let ns = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;
        let sheet = format!(
            r#"<worksheet {ns}><sheetViews><sheetView><pane ySplit="2" topLeftCell="A3" state="frozen"/></sheetView></sheetViews><sheetData><row r="2"><c r="A2" t="inlineStr"><is><t>품목</t></is></c><c r="B2" t="inlineStr"><is><t>{{{{제목}}}}</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>{{{{#항목}}}}{{{{품목}}}}</t></is></c><c r="B3" t="inlineStr"><is><t>{{{{수량}}}}{{{{/항목}}}}</t></is></c></row><row r="4"><c r="B4"><f>SUM(B3:B3)</f><v>0</v></c></row></sheetData><autoFilter ref="A2:B3"/><mergeCells count="2"><mergeCell ref="A4:A5"/><mergeCell ref="C2:C3"/></mergeCells><conditionalFormatting sqref="B3 B4:B9"><cfRule type="expression" priority="1"><formula>B3&gt;$B$4</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="list" sqref="B3" prompt="a > b"><formula1>$B$4:$B$9</formula1></dataValidation></dataValidations><hyperlinks><hyperlink ref="A4" display="x"/></hyperlinks><rowBreaks count="2"><brk id="3" max="16383"/><brk id="5" max="16383"/></rowBreaks></worksheet>"#
        );
        let form = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="견적 1" sheetId="1" r:id="rId1"/><sheet name="표지" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">'견적 1'!$A$1:$B$4</definedName><definedName name="총액">'견적 1'!$B$4</definedName></definedNames></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="t/worksheet" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", &sheet),
            (
                "xl/worksheets/sheet2.xml",
                r#"<worksheet><sheetData><row r="4"><c r="B4"><f>'견적 1'!B4+B5</f><v>0</v></c><c r="C4"><f>총액*2</f><v>0</v></c><c r="D4"><f>VLOOKUP(1,'견적 1'!A3:B4,2,0)</f><v>9</v></c><c r="E4"><f>B5+1</f><v>77</v></c></row><row r="5"><c r="B5"><v>1</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                r#"<Relationships><Relationship Id="r1" Type="t/table" Target="../tables/table1.xml"/><Relationship Id="r2" Type="t/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="r3" Type="t/comments" Target="../comments1.xml"/><Relationship Id="r4" Type="t/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>"#,
            ),
            (
                "xl/tables/table1.xml",
                r#"<table id="1" ref="A2:B3"><autoFilter ref="A2:B3"/><tableColumns count="2"><tableColumn id="1" name="품목"/><tableColumn id="2" name="{{제목}}"/></tableColumns></table>"#,
            ),
            (
                "xl/drawings/drawing1.xml",
                r#"<xdr:wsDr><xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>7</xdr:rowOff></xdr:from><xdr:to><xdr:col>1</xdr:col><xdr:row>6</xdr:row></xdr:to><xdr:sp><xdr:txBody><a:p><a:r><a:rPr lang="ko-KR"/><a:t>담당 {{고</a:t></a:r><a:r><a:t>객}}</a:t></a:r></a:p></xdr:txBody></xdr:sp></xdr:twoCellAnchor><xdr:oneCellAnchor><xdr:from><xdr:row>1</xdr:row></xdr:from></xdr:oneCellAnchor></xdr:wsDr>"#,
            ),
            (
                "xl/comments1.xml",
                r#"<comments><commentList><comment ref="B4" authorId="0"><text><r><t>합계: {{고객}}</t></r></text></comment></commentList></comments>"#,
            ),
            (
                "xl/drawings/vmlDrawing1.vml",
                r#"<xml><x:Anchor>2, 15, 3, 2, 4, 31, 6, 1</x:Anchor><x:Row>3</x:Row></xml>"#,
            ),
            (
                "xl/charts/chart1.xml",
                r#"<c:chart><c:title><a:p><a:r><a:t>{{제목}}</a:t></a:r></a:p></c:title><c:f>'견적 1'!$B$3:$B$3</c:f><c:f>'견적 1'!$B$4</c:f></c:chart>"#,
            ),
        ]);
        let out = fill("a.xlsx", &form, &items(3), &design()).unwrap();
        let got = |name: &str| part(&out, name).unwrap();
        for (name, want) in [
            (
                "xl/worksheets/sheet1.xml",
                r#"<c r="B6"><f>SUM(B3:B5)</f><v>6</v></c>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<pane ySplit="2" topLeftCell="A3" state="frozen"/>"#,
            ),
            ("xl/worksheets/sheet1.xml", r#"<autoFilter ref="A2:B5"/>"#),
            (
                "xl/worksheets/sheet1.xml",
                r#"<mergeCell ref="A6:A7"/><mergeCell ref="C2:C5"/>"#,
            ),
            ("xl/worksheets/sheet1.xml", r#"sqref="B3:B5 B6:B11""#),
            (
                "xl/worksheets/sheet1.xml",
                r#"<formula>B3&gt;$B$6</formula>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"sqref="B3:B5" prompt="a > b"><formula1>$B$6:$B$11</formula1>"#,
            ),
            ("xl/worksheets/sheet1.xml", r#"<hyperlink ref="A6""#),
            (
                "xl/worksheets/sheet1.xml",
                r#"<brk id="5" max="16383"/><brk id="7" max="16383"/>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<f>'견적 1'!B6+B5</f><v>7</v>"#,
            ),
            ("xl/worksheets/sheet2.xml", r#"<f>총액*2</f><v>12</v>"#),
            // Not worked out here: no old result left to be taken for the new one.
            (
                "xl/worksheets/sheet2.xml",
                r#"<f>VLOOKUP(1,'견적 1'!A3:B6,2,0)</f></c>"#,
            ),
            // Not reached by the values: as the form has it.
            ("xl/worksheets/sheet2.xml", r#"<f>B5+1</f><v>77</v>"#),
            ("xl/workbook.xml", r#"'견적 1'!$A$1:$B$6<"#),
            ("xl/workbook.xml", r#"'견적 1'!$B$6<"#),
            (
                "xl/tables/table1.xml",
                r#"ref="A2:B5"><autoFilter ref="A2:B5"/>"#,
            ),
            ("xl/tables/table1.xml", r#"name="2026 견적""#),
            (
                "xl/drawings/drawing1.xml",
                r#"<xdr:row>6</xdr:row><xdr:rowOff>7</xdr:rowOff></xdr:from><xdr:to><xdr:col>1</xdr:col><xdr:row>8</xdr:row>"#,
            ),
            (
                "xl/drawings/drawing1.xml",
                r#"<xdr:oneCellAnchor><xdr:from><xdr:row>1</xdr:row>"#,
            ),
            (
                "xl/drawings/drawing1.xml",
                r#"<a:t>담당 a</a:t></a:r><a:r><a:t></a:t>"#,
            ),
            ("xl/comments1.xml", r#"ref="B6""#),
            ("xl/comments1.xml", "합계: a"),
            (
                "xl/drawings/vmlDrawing1.vml",
                r#"2, 15, 5, 2, 4, 31, 8, 1</x:Anchor><x:Row>5<"#,
            ),
            (
                "xl/charts/chart1.xml",
                r#"<c:f>'견적 1'!$B$3:$B$5</c:f><c:f>'견적 1'!$B$6</c:f>"#,
            ),
            ("xl/charts/chart1.xml", "<a:t>2026 견적</a:t>"),
        ] {
            assert!(got(name).contains(want), "{want}\n{}", got(name));
        }
    }

    /// Joined cells: each item's row is joined as the marked one, and a table's values go
    /// in cells that show (`{{표}}` in a cell joined over its place is parted again; in a
    /// form whose rows are joined, the columns follow them). They went under the joined
    /// cell and were not seen.
    #[test]
    fn values_go_in_cells_that_show() {
        let form = |rows: &str, merges: &str| {
            zipped(&[
                ("[Content_Types].xml", "<Types/>"),
                ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
                (
                    "xl/worksheets/sheet1.xml",
                    &format!(
                        r#"<worksheet><sheetData>{rows}</sheetData><mergeCells count="1">{merges}</mergeCells></worksheet>"#
                    ),
                ),
            ])
        };
        let words =
            |r: &str, w: &str| format!(r#"<c r="{r}" t="inlineStr"><is><t>{w}</t></is></c>"#);
        let made = |form: &[u8], text: &str| {
            fill("a.xlsx", form, text, &design())
                .map(|out| part(&out, "xl/worksheets/sheet1.xml").unwrap())
        };
        let text =
            "| 품목 | 수량 | 금액 |\n|---|---|---|\n| 라떼 | 2 | 9000 |\n| 모카 | 1 | 5000 |";
        let has = |sheet: &str, r: &str, w: &str| {
            let cell = Regex::new(&format!(r#"<c r="{r}"[^>]*>(?:<is><t[^>]*>|<v>){w}<"#)).unwrap();
            assert!(cell.is_match(sheet), "{r} {w}: {sheet}");
        };
        // Joined over the whole place, with a line under it.
        let sheet = made(
            &form(
                &format!(
                    r#"<row r="1">{}</row><row r="2">{}</row>"#,
                    words("A1", "{{표}}"),
                    words("A2", "끝")
                ),
                r#"<mergeCell ref="A1:C1"/>"#,
            ),
            text,
        )
        .unwrap();
        assert!(!sheet.contains("mergeCell"), "{sheet}");
        for (r, w) in [
            ("A1", "품목"),
            ("B1", "수량"),
            ("C1", "금액"),
            ("B3", "1"),
            ("A4", "끝"),
        ] {
            has(&sheet, r, w);
        }
        // The form's own rows are joined: B and C are one column.
        let line = |r: u32| {
            format!(
                r#"<row r="{r}"><c r="A{r}" s="1"/><c r="B{r}" s="1"/><c r="C{r}" s="1"/><c r="D{r}" s="1"/></row>"#
            )
        };
        let sheet = made(
            &form(
                &format!(
                    r#"<row r="1">{}</row>{}<row r="3">{}</row>"#,
                    words("A1", "{{표}}"),
                    line(2),
                    words("A3", "끝")
                ),
                r#"<mergeCell ref="A1:D1"/><mergeCell ref="B2:C2"/>"#,
            ),
            text,
        )
        .unwrap();
        for (r, w) in [
            ("A1", "품목"),
            ("B1", "수량"),
            ("D1", "금액"),
            ("D2", "9000"),
            ("B3", "1"),
            ("D3", "5000"),
            ("A4", "끝"),
        ] {
            has(&sheet, r, w);
        }
        for m in ["B1:C1", "B2:C2", "B3:C3"] {
            assert!(
                sheet.contains(&format!(r#"<mergeCell ref="{m}"/>"#)),
                "{sheet}"
            );
        }
        assert!(
            sheet.contains(r#"<c r="C3" s="1"/>"#),
            "the lines go on: {sheet}"
        );
        // A repeated row with a joined cell, and a label joined over the form's rows.
        let sheet = made(
            &form(
                &format!(
                    r#"<row r="3">{}{}{}</row><row r="4"><c r="E4"/></row><row r="5">{}</row>"#,
                    words("A3", "구분"),
                    words("B3", "{{#항목}}{{품목}}"),
                    words("D3", "{{수량}}{{/항목}}"),
                    words("A5", "끝")
                ),
                r#"<mergeCell ref="A3:A4"/><mergeCell ref="B3:C3"/><mergeCell ref="A5:D5"/>"#,
            ),
            &items(4),
        )
        .unwrap();
        for m in ["A3:A6", "B3:C3", "B4:C4", "B6:C6", "A7:D7"] {
            assert!(
                sheet.contains(&format!(r#"<mergeCell ref="{m}"/>"#)),
                "{m}: {sheet}"
            );
        }
        assert_eq!(sheet.matches("구분").count(), 1, "{sheet}");
        has(&sheet, "D6", "4");
        has(&sheet, "A7", "끝");
        // An item's cell joined to the row under it cannot be made once per item.
        let err = made(
            &form(
                &format!(
                    r#"<row r="3">{}</row>"#,
                    words("A3", "{{#항목}}{{품목}}{{/항목}}")
                ),
                r#"<mergeCell ref="A3:A4"/>"#,
            ),
            &items(2),
        )
        .unwrap_err();
        assert!(err.contains("{{#항목}}") && err.contains("합친"), "{err}");
    }

    /// Days in a workbook counted from 1904 (a Mac's) are four years on; a cell of words
    /// (`@`) keeps a number as typed; more than a cell holds is an error naming it, where
    /// Excel would not open the file at all.
    #[test]
    fn a_cells_own_rules_are_kept() {
        let form = |styles: &str| {
            zipped(&[
                ("[Content_Types].xml", "<Types/>"),
                (
                    "xl/workbook.xml",
                    r#"<workbook><workbookPr date1904="1"/><sheets><sheet name="s" sheetId="1" r:id="r1"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships><Relationship Id="r1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                ("xl/styles.xml", styles),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData><row r="1"><c r="A1" s="2" t="inlineStr"><is><t>{{일자}}</t></is></c><c r="B1" s="1" t="inlineStr"><is><t>{{계좌}}</t></is></c></row></sheetData></worksheet>"#,
                ),
            ])
        };
        let text = r#"{"일자": "2026-12-22", "계좌": "1,200.5"}"#;
        let out = fill("a.xlsx", &form(STYLES), text, &design()).unwrap();
        assert_eq!(
            crate::attach::excel_sheets(&out).unwrap()[0].2[0][0],
            "2026-12-22"
        );
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(r#"<c r="B1" s="1"><v>1200.5</v></c>"#),
            "{sheet}"
        );
        let as_typed = STYLES.replace(r#"<xf numFmtId="164"/>"#, r#"<xf numFmtId="49"/>"#);
        let out = fill("a.xlsx", &form(&as_typed), text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sheet.contains(">1,200.5</t>"), "{sheet}");
        let long = |n: usize| format!(r#"{{"일자": "x", "계좌": "{}"}}"#, "가".repeat(n));
        assert!(fill("a.xlsx", &form(STYLES), &long(32_767), &design()).is_ok());
        let err = fill("a.xlsx", &form(STYLES), &long(32_768), &design()).unwrap_err();
        assert!(err.contains("'B1'") && err.contains("32768"), "{err}");
    }

    #[test]
    fn r24_x2_won_dropped() {
        for code in [
            r#"<styleSheet><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="41"/></cellXfs></styleSheet>"#,
            r##"<styleSheet><numFmts count="1"><numFmt numFmtId="170" formatCode="#,##0;[Red]-#,##0"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="170"/></cellXfs></styleSheet>"##,
        ] {
            let form = zipped(&[
                ("[Content_Types].xml", "<Types/>"),
                ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
                ("xl/styles.xml", code),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>{{합계}}원</t></is></c></row></sheetData></worksheet>"#,
                ),
            ]);
            let out = fill("a.xlsx", &form, r#"{"합계":"1,234,000"}"#, &design()).unwrap();
            let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
            let styles = part(&out, "xl/styles.xml").unwrap();
            assert!(
                sheet.contains('원') || styles.contains('원'),
                "{sheet}\n{styles}"
            );
        }
    }

    /// Lines in a cell break as they do in the text (Excel ran them together), in the
    /// cell's own format otherwise, and the row is as high as they are.
    #[test]
    fn lines_in_a_cell_break() {
        let styles = r#"<styleSheet><cellXfs count="3"><xf numFmtId="0"/><xf numFmtId="0" borderId="1" applyAlignment="1"><alignment horizontal="center" shrinkToFit="1"/><protection locked="0"/></xf><xf numFmtId="0"><alignment wrapText="1"/></xf></cellXfs><cellStyles/></styleSheet>"#;
        let form = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            ("xl/styles.xml", styles),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row r="1" ht="17"><c r="A1" s="1" t="inlineStr"><is><t>{{글}}</t></is></c><c r="B1" t="inlineStr"><is><t>{{글}}</t></is></c><c r="C1" s="2" t="inlineStr"><is><t>{{글}}</t></is></c></row><row r="2" ht="17" customHeight="1"><c r="A2" s="1" t="inlineStr"><is><t>{{글}}</t></is></c><c r="B2" s="1" t="inlineStr"><is><t>{{줄}}</t></is></c></row></sheetData></worksheet>"#,
            ),
        ]);
        let text = r#"{"글": "가\n나", "줄": "하나"}"#;
        let out = fill("a.xlsx", &form, text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        for want in [
            r#"<row r="1"><c r="A1" s="3""#,
            r#"<c r="B1" s="4""#,
            r#"<c r="C1" s="2""#,
            r#"<row r="2" ht="17" customHeight="1"><c r="A2" s="3""#,
            r#"<c r="B2" s="1""#,
        ] {
            assert!(sheet.contains(want), "{want}\n{sheet}");
        }
        let styles = part(&out, "xl/styles.xml").unwrap();
        for want in [
            r#"<cellXfs count="5">"#,
            r#"<xf numFmtId="0" borderId="1" applyAlignment="1"><alignment horizontal="center" wrapText="1"/><protection locked="0"/></xf><xf numFmtId="0" applyAlignment="1"><alignment wrapText="1"/></xf></cellXfs>"#,
        ] {
            assert!(styles.contains(want), "{want}\n{styles}");
        }
    }

    /// Page headers are filled: `&` as Excel writes it, a number after a size apart from
    /// it, and no more than Excel takes. A place in a sheet's name is an error.
    #[test]
    fn page_headers_are_filled() {
        let form = |name: &str| {
            zipped(&[
                ("[Content_Types].xml", "<Types/>"),
                (
                    "xl/workbook.xml",
                    &format!(
                        r#"<workbook><sheets><sheet name="{name}" sheetId="1" r:id="r1"/></sheets></workbook>"#
                    ),
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships><Relationship Id="r1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData/><headerFooter><oddHeader>&amp;L{{회사}}&amp;C&amp;14{{제목}}</oddHeader><oddFooter>&amp;P/&amp;N</oddFooter></headerFooter></worksheet>"#,
                ),
            ])
        };
        let text = r#"{"회사": "R&D <랩>", "제목": "2026 견적"}"#;
        let out = fill("a.xlsx", &form("견적"), text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(
                "<oddHeader>&amp;LR&amp;&amp;D &lt;랩&gt;&amp;C&amp;14 2026 견적</oddHeader>"
            ),
            "{sheet}"
        );
        let long = format!(r#"{{"회사": "{}", "제목": "x"}}"#, "가".repeat(250));
        assert!(
            fill("a.xlsx", &form("견적"), &long, &design())
                .unwrap_err()
                .contains("255")
        );
        let err = fill("a.xlsx", &form("{{제목}}"), text, &design()).unwrap_err();
        assert!(
            err.contains("시트 이름") && err.contains("{{제목}}"),
            "{err}"
        );
    }

    /// The whole text in a form: in a Word paragraph of its own, laid out in that
    /// paragraph's look (headings bold, lists, tables); anywhere else its words without
    /// the marks. It went in raw, `# 제목` and `|---|` and all.
    #[test]
    fn markdown_goes_in_as_what_it_means() {
        let form = word_form(
            r#"<w:p><w:pPr><w:pStyle w:val="Body"/><w:sectPr><w:pgSz w:w="8000"/><w:pgMar w:left="1000" w:right="1000"/></w:sectPr></w:pPr><w:r><w:rPr><w:sz w:val="22"/></w:rPr><w:t>{{본문}}</w:t></w:r></w:p><w:p><w:r><w:t>요지: {{input}}</w:t></w:r></w:p>"#,
        );
        let text = "```json\n{\"고객\": \"한빛\"}\n```\n# 제목\n\n첫 줄\n둘째 줄\n\n- **첫째**\n  - 속\n\n| 품목 | 수량 |\n|---|--:|\n| 라떼 | 2 |\n\n[링크](https://a.kr)";
        let doc = doc_of(&fill("a.docx", &form, text, &design()).unwrap());
        assert!(well_formed(&doc).is_ok(), "{doc}");
        let look =
            r#"<w:pPr><w:pStyle w:val="Body"/></w:pPr><w:r><w:rPr><w:sz w:val="22"/></w:rPr>"#;
        for want in [
            &format!(
                r#"<w:p>{look}<w:t xml:space="preserve"></w:t></w:r><w:r><w:rPr><w:b/><w:sz w:val="22"/></w:rPr><w:t xml:space="preserve">제목</w:t>"#
            ),
            &format!(
                r#"<w:p>{look}<w:t xml:space="preserve">첫 줄</w:t><w:br/><w:t xml:space="preserve">둘째 줄</w:t>"#
            ),
            &format!(r#"<w:p>{look}<w:t xml:space="preserve">• </w:t>"#),
            &format!(r#"<w:p>{look}<w:t xml:space="preserve">  • 속</w:t>"#),
        ] {
            assert!(doc.contains(want.as_str()), "{want}\n{doc}");
        }
        assert_eq!(doc.matches("<w:tbl>").count(), 1, "{doc}");
        assert!(
            doc.contains(r#"<w:tblW w:w="6000""#),
            "as wide as the page's own: {doc}"
        );
        assert_eq!(doc.matches("<w:sectPr>").count(), 1, "{doc}");
        assert!(
            doc.contains(">링크 (https://a.kr)</w:t></w:r></w:p>"),
            "in the form's own paragraph: {doc}"
        );
        let own = &doc[..doc.find("요지").unwrap()];
        assert!(!own.contains("고객"), "본문 has no JSON: {own}");
        for raw in ["# 제목", "|---", "**", "[링크]", "- 속"] {
            assert!(!doc.contains(raw), "{raw}: {doc}");
        }
        assert!(
            doc.contains("품목 | 수량"),
            "among words, a table is lines: {doc}"
        );
        // Nothing but JSON: no body to put in.
        let err = fill("a.docx", &form, r#"{"고객": "한빛"}"#, &design()).unwrap_err();
        assert!(err.contains("{{본문}}"), "{err}");
        // A field of that name is meant by it.
        let doc = doc_of(&fill("a.docx", &form, r#"{"본문": "값"} 밖"#, &design()).unwrap());
        assert!(doc.contains(">값<"), "{doc}");
        // In a cell too; one line that only looks like a mark is a value.
        let cell = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{{본문}}</t></is></c><c r="B1" t="inlineStr"><is><t>{{호기}}</t></is></c><c r="C1" t="inlineStr"><is><t>{{메모}}</t></is></c></row></sheetData></worksheet>"#,
            ),
        ]);
        let text = "{\"호기\": \"# 3\", \"메모\": \"**중요** `a_b`\"}\n\n## 요약\n- 하나\n1. 둘";
        let out = fill("a.xlsx", &cell, text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        for want in [">요약\n• 하나\n1. 둘</t>", "># 3</t>", ">중요 a_b</t>"] {
            assert!(sheet.contains(want), "{want}\n{sheet}");
        }
    }

    /// The inspector says which places a form has, whether what comes in fills them, and
    /// makes the extraction node for them; the filled run needs nothing written by hand.
    #[test]
    fn a_form_is_looked_at_before_it_is_filled() {
        let ctx = egui::Context::default();
        let mut app = crate::state::App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.nodes.clear();
        let form = word_form(
            r#"<w:p><w:r><w:t>{{고</w:t></w:r><w:r><w:t>객}} 귀하</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{{#항목}}{{품목}}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{{수량}}{{/항목}}</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>{{끝}}</w:t></w:r></w:p>"#,
        );
        let dir = std::env::temp_dir().join(format!("symphony-formlook-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("form.docx");
        std::fs::write(&path, form).unwrap();
        for (title, prompt) in [("글", "p"), ("저장", "a.docx")] {
            app.add_node(title.to_string(), prompt.to_string(), true);
        }
        let (src, save) = (app.nodes[0].id, app.nodes[1].id);
        app.nodes[1].mode = crate::node::NodeMode::FileWrite;
        app.nodes[1].inputs = vec![src];
        app.nodes[1].form_file = Some(path.display().to_string());
        let looked = |app: &mut crate::state::App| {
            app.form_look(&ctx, save);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            loop {
                let seen = app.form_look(&ctx, save);
                if !app.form_seen_waits()
                    && let Some(seen) = seen
                {
                    return seen;
                }
                assert!(std::time::Instant::now() < until, "the look never came");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let found = looked(&mut app);
        let Ok(seen) = found.as_ref() else {
            panic!("not read");
        };
        assert_eq!(
            crate::formcheck::listed(&seen.places),
            "고객, 항목(품목·수량), 끝"
        );
        assert!(seen.filled.is_none(), "nothing comes in yet");
        app.nodes[0].output = "라떼 두 잔".to_string();
        let found = looked(&mut app);
        let trouble = found.as_ref().as_ref().ok().unwrap().filled.clone();
        let trouble = trouble.unwrap().unwrap_err();
        assert!(
            trouble.contains("{{항목}}, {{고객}}"),
            "the list is not there, its mark is where it should be: {trouble}"
        );
        app.add_form_extraction(save);
        let made = app.nodes.last().unwrap().clone();
        assert_eq!(made.mode, crate::node::NodeMode::Extract);
        assert_eq!(made.prompt, "고객\n항목[].품목\n항목[].수량\n끝");
        assert_eq!(made.inputs, [src]);
        assert_eq!(
            app.nodes[1].inputs,
            [made.id],
            "values only: the text is not needed"
        );
        app.nodes.last_mut().unwrap().output =
            r#"{"고객": "a", "항목": [{"품목": "라떼", "수량": "2"}], "끝": ""}"#.to_string();
        let found = looked(&mut app);
        let filled = &found.as_ref().as_ref().ok().unwrap().filled;
        assert_eq!(*filled, Some(Ok(vec!["끝".to_string()])));
        // The form changed outside is read again when asked to.
        std::fs::write(
            &path,
            word_form("<w:p><w:r><w:t>없음 {{본문}}</w:t></w:r></w:p>"),
        )
        .unwrap();
        app.look_at_form_again();
        let found = looked(&mut app);
        let seen = found.as_ref().as_ref().ok().unwrap();
        assert_eq!(crate::formcheck::listed(&seen.places), "본문");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An Excel form's places, a repeated row's together.
    #[test]
    fn an_excel_forms_places_are_listed() {
        let form = excel_form(
            r#"<row r="3"><c r="A3" s="1" t="s"><v>1</v></c><c r="B3" t="s"><v>2</v></c><c r="C3" s="1" t="s"><v>3</v></c></row>"#,
        );
        let dir = std::env::temp_dir().join(format!("symphony-formwords-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("form.xlsx");
        std::fs::write(&path, form).unwrap();
        let words = form_words(&path.display().to_string()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            words
                .iter()
                .any(|w| w.contains("{{#항목}}") && w.contains("{{/항목}}")),
            "a repeated row in one piece: {words:?}"
        );
    }

    /// Every place the filling looks for is in the list the inspector shows, wherever in the
    /// workbook it stands. Those in text boxes, chart titles and notes were not: the
    /// extraction node made for the form left them out, and the save failed.
    #[test]
    fn every_place_that_is_filled_is_listed() {
        let form = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="견적" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{{칸}}</t></is></c></row></sheetData><headerFooter><oddHeader>&amp;L{{머리글}}</oddHeader></headerFooter></worksheet>"#,
            ),
            (
                "xl/drawings/drawing1.xml",
                r#"<xdr:wsDr><xdr:sp><xdr:txBody><a:p><a:r><a:t>담당 {{상</a:t></a:r><a:r><a:t>자}}</a:t></a:r></a:p></xdr:txBody></xdr:sp></xdr:wsDr>"#,
            ),
            (
                "xl/charts/chart1.xml",
                r#"<c:chart><c:title><a:p><a:r><a:t>{{차트}}</a:t></a:r></a:p></c:title></c:chart>"#,
            ),
            (
                "xl/comments1.xml",
                r#"<comments><commentList><comment ref="A1"><text><r><t>{{메모}}</t></r></text></comment></commentList></comments>"#,
            ),
        ]);
        let missing = fill("a.xlsx", &form, "글", &design()).unwrap_err();
        let dir = std::env::temp_dir().join(format!("symphony-formall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("form.xlsx");
        std::fs::write(&path, form).unwrap();
        let words = form_words(&path.display().to_string()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let listed: Vec<String> = words
            .iter()
            .flat_map(|w| places(w))
            .map(|(_, _, name)| name)
            .collect();
        for name in ["칸", "머리글", "상자", "차트", "메모"] {
            assert!(missing.contains(&format!("{{{{{name}}}}}")), "{missing}");
            assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}");
        }
    }

    /// Fills the forms real Excel and Word made (`form_*` in OFFICE_DIR) and writes the
    /// app's own files next to them, for the real programs to open:
    /// `packaging/windows/check_office.ps1` makes the forms, runs this and checks them.
    #[test]
    #[ignore]
    fn office_files_for_the_real_programs() {
        let dir = std::path::PathBuf::from(std::env::var_os("OFFICE_DIR").expect("OFFICE_DIR"));
        let items: Vec<String> = [
            ("라떼", 2, "4,500"),
            ("모카", 1, "5,000원"),
            ("바닐라 라떼", 12, "5,500"),
            ("콜드브루", 7, "4,900"),
            ("쿠키", 30, "1,250.5"),
        ]
        .iter()
        .map(|(a, b, c)| format!(r#"{{"품목": "{a}", "수량": {b}, "단가": "{c}"}}"#))
        .collect();
        let quote = format!(
            r#"{{"고객": "R&D <한빛상사>", "일자": "2026-12-22", "번호": "2026-7", "담당": "김", "비고": "**부가세** 별도", "손익": "-1,234", "어림": "$1,234", "증가": "+15000000", "감소": "-15000000", "항목": [{}]}}"#,
            items.join(", ")
        );
        let table: String = "| 품목 | 수량 | 금액 |\n|---|--:|--:|\n".to_string()
            + &(1..=6)
                .map(|i| format!("| 품목 {i} | {i} | {}원 |\n", i * 1000))
                .collect::<String>();
        let report = format!(
            "```json\n{quote}\n```\n\n# 월간 판매 보고\n\n이번 달은 **라떼**가 가장 많이 팔렸습니다.\n\n## 표\n\n{table}\n## 할 일\n\n1. 재고 확인\n2. 가격 검토\n   - 원두\n   - 우유\n3. [보고서](https://example.com) 보내기\n\n| 날짜 | 비율 | 값 |\n|---|---|---|\n| 2026-12-01 | 12.5% | 1,200 |\n| 미정 | - | -5 |\n| 2026-12-03 | 7% | =1+1 |\n| 2026-12-04 | 3% | +15000000 |\n"
        );
        let mut made = 0;
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("form_") else {
                continue;
            };
            let path = entry.path().display().to_string();
            let bytes =
                fill_file(&path, &report, &design()).unwrap_or_else(|e| panic!("{name}: {e}"));
            std::fs::write(dir.join(format!("made_{rest}")), bytes.bytes).unwrap();
            made += 1;
        }
        assert!(made > 0, "no forms in {}", dir.display());
        for ext in ["xlsx", "docx", "pptx", "hwpx", "pdf"] {
            let path = dir.join(format!("app.{ext}"));
            let lang = crate::i18n::Lang::Ko;
            let bytes =
                crate::filegen::render_as_text(lang, &path, &report, "월간 판매 보고", &design())
                    .unwrap_or_else(|e| panic!("app.{ext}: {e}"));
            std::fs::write(&path, bytes).unwrap();
        }
    }

    /// `{{…}}` in an item's own words is words: the repeated row's values were read again
    /// for places, and one was filled in or refused as unknown.
    #[test]
    fn a_value_with_braces_stays_as_it_is() {
        let form = word_form(
            r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>{{#항목}}{{품목}}{{/항목}}</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>{{고객}}</w:t></w:r></w:p>"#,
        );
        for value in ["템플릿 {{name}} 설명", "앞 {{고객}} 뒤", "{", "}}{{"] {
            let text = format!(r#"{{"고객": "{value}", "항목": [{{"품목": "{value}"}}]}}"#);
            let doc = doc_of(&fill("a.docx", &form, &text, &design()).unwrap());
            assert_eq!(doc.matches(value).count(), 2, "{value}: {doc}");
            assert!(!doc.contains(HELD), "{doc}");
        }
    }

    /// A date goes in as a date only in a date cell, a percent only in a percent cell;
    /// a `{{표}}` cell spreads its table over the empty cells beside and below it.
    #[test]
    fn excel_values_and_tables_follow_the_cells_formats() {
        let shared = r#"<sst><si><t>{{일자}}</t></si><si><t>{{비율}}</t></si><si><t>{{일자}}</t></si><si><t>{{표}}</t></si></sst>"#;
        let sheet = r#"<worksheet><sheetData><row r="1"><c r="A1" s="2" t="s"><v>0</v></c><c r="B1" s="3" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row><row r="2"><c r="A2" s="1" t="s"><v>3</v></c></row><row r="4"><c r="B4" s="1"/></row></sheetData></worksheet>"#;
        let form = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            ("xl/sharedStrings.xml", shared),
            ("xl/styles.xml", STYLES),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let text = "{\"일자\": \"2026-12-22\", \"비율\": \"12%\"}\n\n| 품목 | 금액 |\n|---|---|\n| 라떼 | 4,500 |\n| 모카 | 5,000 |";
        let out = fill("a.xlsx", &form, text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(r#"<c r="A1" s="2"><v>46378</v></c>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="B1" s="3"><v>0.12</v></c>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(
                r#"<c r="C1" t="inlineStr"><is><t xml:space="preserve">2026-12-22</t></is></c>"#
            ),
            "{sheet}"
        );
        assert!(
            sheet.contains(
                r#"<c r="A2" s="1" t="inlineStr"><is><t xml:space="preserve">품목</t></is></c>"#
            ),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="B3" s="1"><v>4500</v></c>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"<c r="B4" s="1"><v>5000</v></c>"#),
            "the form's own cell look kept"
        );
        assert!(
            part(&out, "xl/workbook.xml")
                .unwrap()
                .contains(r#"<sheets/><calcPr fullCalcOnLoad="1"/>"#)
        );
        // A table over a filled cell is refused.
        let taken = r#"<worksheet><sheetData><row r="2"><c r="A2" t="s"><v>3</v></c><c r="B2" t="s"><v>0</v></c></row></sheetData></worksheet>"#;
        let form = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook/>"),
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>메모</t></si><si/><si/><si><t>{{표}}</t></si></sst>"#,
            ),
            ("xl/worksheets/sheet1.xml", taken),
        ]);
        let err = fill("a.xlsx", &form, text, &design()).unwrap_err();
        assert!(err.contains("빈 칸이 모자랍니다"), "{err}");
    }

    /// A save node with a form saves the form filled in, each time as a new file (the form
    /// and the first file untouched); a file of another kind is an error, not a plain
    /// file made instead. A file node does the same.
    #[test]
    fn a_save_node_saves_its_form_filled_in() {
        let dir = std::env::temp_dir().join(format!("symphony-form-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let form_path = dir.join("견적.dotx");
        let form = word_form(r#"<w:p><w:r><w:t>{{고객}} 귀하</w:t></w:r></w:p>"#);
        std::fs::write(&form_path, &form).unwrap();
        let form_name = form_path.display().to_string();
        let lang = crate::i18n::Lang::Ko;
        let out = dir.join("out.docx");
        let text = r#"{"고객": "한빛"}"#;
        let save = |paths: &[std::path::PathBuf]| {
            let form = (Some(form_name.as_str()), false);
            crate::sysout::save_all_form(lang, paths, text, "견적", &design(), form)
        };
        let done = save(std::slice::from_ref(&out)).unwrap();
        assert!(done.contains("out.docx"), "{done}");
        assert!(doc_of(&std::fs::read(&out).unwrap()).contains("한빛 귀하"));
        let again = save(std::slice::from_ref(&out)).unwrap();
        assert!(again.contains("out (2).docx"), "{again}");
        assert_eq!(
            std::fs::read(&form_path).unwrap(),
            form,
            "the form is never written"
        );
        let err = save(&[dir.join("out.pdf")]).unwrap_err();
        assert!(err.contains(".docx"), "{err}");
        assert!(!dir.join("out.pdf").exists());
        // Next to another file, the form fills its own kind and the other is laid out.
        let both = save(&[dir.join("b.md"), dir.join("b.docx")]).unwrap();
        assert!(both.contains("b.md") && both.contains("b.docx"), "{both}");
        let ctx = crate::run::LocalCtx {
            file_dir: dir.clone(),
            allow_private: false,
            timeout: std::time::Duration::from_secs(1),
            alarm: Default::default(),
            vars: Vec::new(),
            lang,
            form: Some((form_name.clone(), design())),
            design: design(),
            ai: false,
        };
        let run_with = |spec: &str, text: &str| {
            let input = [crate::exec::InputDoc {
                title: "추출".to_string(),
                text: text.to_string(),
            }];
            crate::run::run_local(
                crate::node::NodeMode::FileWrite,
                spec,
                &input,
                &[],
                &ctx,
                &std::sync::atomic::AtomicBool::new(false),
            )
        };
        let run = |spec: &str| run_with(spec, text);
        let crate::run::JobResult::Text(said) = run("c.docx") else {
            panic!("the file node saved nothing");
        };
        assert!(
            said.contains("c.docx") && !said.contains("빈 자리"),
            "{said}"
        );
        // A place its text has nothing for is named, by both nodes.
        let hollow = r#"{"고객": null}"#;
        let crate::run::JobResult::Text(said) = run_with("d.docx", hollow) else {
            panic!("the file node saved nothing");
        };
        assert!(said.ends_with("빈 자리 1개: 고객"), "{said}");
        let form = (Some(form_name.as_str()), false);
        let to = [dir.join("e.docx")];
        let said = crate::sysout::save_all_form(lang, &to, hollow, "견적", &design(), form);
        assert!(
            said.as_ref().is_ok_and(|s| s.contains("빈 자리 1개: 고객")),
            "{said:?}"
        );
        assert!(doc_of(&std::fs::read(dir.join("c.docx")).unwrap()).contains("한빛 귀하"));
        let crate::run::JobResult::Error(e) = run("c.txt") else {
            panic!("a text file next to a Word form");
        };
        assert!(e.display(lang).contains(".docx"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The form's path is this PC's: kept in the person's own file, never in a shared
    /// one, nor taken from a file or clipboard text from elsewhere; macros are refused.
    #[test]
    fn a_form_stays_on_this_pc() {
        let ctx = eframe::egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        app.add_node("저장".to_string(), "out.docx".to_string(), true);
        let id = app.nodes[0].id;
        app.set_form_file(id, r"C:\forms\a.docx");
        assert_eq!(app.nodes[0].form_file, None, "not a save node");
        app.nodes[0].mode = crate::node::NodeMode::SystemWrite;
        app.set_form_file(id, r"C:\forms\a.docm");
        assert_eq!(app.nodes[0].form_file, None);
        assert!(app.status.contains("매크로"), "{}", app.status);
        app.set_form_file(id, r"\\server\forms\a.docx");
        assert_eq!(app.nodes[0].form_file, None);
        app.set_form_file(id, r"C:\Users\me\forms\a.dotx");
        assert_eq!(
            app.nodes[0].form_file.as_deref(),
            Some(r"C:\Users\me\forms\a.dotx")
        );
        assert!(app.dirty);
        let json = app.snapshot().to_json().unwrap();
        let back = crate::store::StoredDoc::from_json(&json).unwrap();
        assert!(back.nodes[0].form_file.is_some(), "own save");
        let shared = app.snapshot().for_sharing().to_json().unwrap();
        assert!(!shared.contains("forms"), "export");
        app.apply_doc(back);
        assert_eq!(app.nodes[0].form_file, None, "a file from elsewhere");
        app.nodes[0].form_file = Some(r"C:\forms\a.docx".to_string());
        app.selected = [app.nodes[0].id].into_iter().collect();
        let text = app.copy_selection().unwrap();
        assert!(app.paste_text(&text, Some([900.0, 500.0])));
        assert_eq!(app.nodes.last().unwrap().form_file, None, "paste");
        assert!(app.nodes[0].form_file.is_some(), "the original keeps it");
        // A copy made on this canvas saves into the same form.
        let original = app.nodes[0].id;
        app.clone_node(original);
        assert_eq!(
            app.nodes.last().unwrap().form_file.as_deref(),
            Some(r"C:\forms\a.docx"),
            "duplicate"
        );
    }

    /// A workbook of sheets, each a list of `cell value` (a number, `=formula`, or words).
    fn book(sheets: &[(&str, &[&str])]) -> Vec<u8> {
        let mut names = String::new();
        let mut rels = String::new();
        let mut parts: Vec<(String, String)> = Vec::new();
        for (i, (name, cells)) in sheets.iter().enumerate() {
            let i = i + 1;
            names.push_str(&format!(
                r#"<sheet name="{name}" sheetId="{i}" r:id="rId{i}"/>"#
            ));
            rels.push_str(&format!(
                r#"<Relationship Id="rId{i}" Type="worksheet" Target="worksheets/sheet{i}.xml"/>"#
            ));
            let mut rows = String::new();
            let mut row = 0;
            for cell in *cells {
                let (at, value) = cell.split_once(' ').unwrap();
                let (_, r) = crate::sheetcalc::cell_ref(at).unwrap();
                if r != row {
                    if row > 0 {
                        rows.push_str("</row>");
                    }
                    rows.push_str(&format!(r#"<row r="{r}">"#));
                    row = r;
                }
                rows.push_str(&if value.starts_with('<') {
                    format!(r#"<c r="{at}" cm="1">{value}</c>"#)
                } else if let Some(f) = value.strip_prefix('=') {
                    format!(r#"<c r="{at}"><f>{f}</f><v>0</v></c>"#)
                } else if value.parse::<f64>().is_ok() {
                    format!(r#"<c r="{at}"><v>{value}</v></c>"#)
                } else {
                    format!(r#"<c r="{at}" t="inlineStr"><is><t>{value}</t></is></c>"#)
                });
            }
            parts.push((
                format!("xl/worksheets/sheet{i}.xml"),
                format!(
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</row></sheetData></worksheet>"#
                ),
            ));
        }
        parts.push(("[Content_Types].xml".into(), "<Types/>".into()));
        parts.push((
            "xl/workbook.xml".into(),
            format!("<workbook><sheets>{names}</sheets></workbook>"),
        ));
        parts.push((
            "xl/_rels/workbook.xml.rels".into(),
            format!("<Relationships>{rels}</Relationships>"),
        ));
        parts.push(("xl/styles.xml".into(), STYLES.into()));
        let parts: Vec<(&str, &str)> = parts
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_str()))
            .collect();
        zipped(&parts)
    }

    /// What the cells of a sheet hold, `cell=value` or `cell=value =formula`.
    fn held(bytes: &[u8], sheet: usize) -> Vec<String> {
        static CELL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"<c r="(\w+)"[^>]*?(?:/>|>(.*?)</c>)"#).unwrap());
        let xml = part(bytes, &format!("xl/worksheets/sheet{sheet}.xml")).unwrap();
        CELL.captures_iter(&xml)
            .filter_map(|c| {
                let body = c.get(2)?.as_str();
                let of = |tag: &str| {
                    let from = body.find(&format!("<{tag}"))?;
                    let from = from + body[from..].find('>')? + 1;
                    Some(&body[from..from + body[from..].find('<')?])
                };
                let value = of("v").or_else(|| of("t")).unwrap_or("?");
                let formula = of("f").map_or(String::new(), |f| format!(" ={f}"));
                Some(format!("{}={value}{formula}", &c[1]))
            })
            .collect()
    }

    fn filled(sheets: &[(&str, &[&str])], text: &str) -> Vec<u8> {
        fill("a.xlsx", &book(sheets), text, &design()).unwrap()
    }

    #[track_caller]
    fn holds(bytes: &[u8], sheet: usize, wanted: &[&str]) {
        let got = held(bytes, sheet);
        for w in wanted {
            assert!(got.iter().any(|g| g == w), "no {w} in {got:?}");
        }
    }

    /// 2026-12-22, F1: a table put over formula rows makes one for each row it brings.
    #[test]
    fn a_table_longer_than_its_formula_rows_carries_them_on() {
        let out = filled(
            &[(
                "견적",
                &[
                    "A2 {{표}}",
                    "D2 금액",
                    "D3 =B3*C3",
                    "D4 =B4*C4",
                    "C5 합계",
                    "D5 =SUM(D3:D4)",
                ],
            )],
            "| 품목 | 수량 | 단가 |\n|---|---|---|\n| 가 | 1 | 100 |\n| 나 | 2 | 100 |\n| 다 | 3 | 100 |\n| 라 | 4 | 100 |",
        );
        holds(
            &out,
            1,
            &[
                "D2=금액",
                "D5=300 =B5*C5",
                "D6=400 =B6*C6",
                "D7=1000 =SUM(D3:D6)",
            ],
        );
    }

    /// F2: a range that is one row of the items, read from another sheet, stays one row.
    #[test]
    fn a_range_of_one_item_row_on_another_sheet_stays_one() {
        let row = |p: &str, n: i32| format!(r#"{{"품목":"{p}","가":{n},"나":{n},"다":{n}}}"#);
        let text = format!(
            r#"{{"항목":[{},{},{}]}}"#,
            row("가", 1),
            row("나", 10),
            row("다", 100)
        );
        let out = filled(
            &[
                (
                    "내역",
                    &[
                        "A3 {{#항목}}{{품목}}",
                        "B3 {{가}}",
                        "C3 {{나}}",
                        "D3 {{다}}{{/항목}}",
                        "A8 끝",
                    ],
                ),
                (
                    "요약",
                    &[
                        "A1 =SUM(내역!B3:D3)",
                        "A2 =SUM(내역!B4:D4)",
                        "A3 =SUM(내역!B5:D5)",
                    ],
                ),
            ],
            &text,
        );
        holds(
            &out,
            2,
            &[
                "A1=3 =SUM(내역!B3:D3)",
                "A2=30 =SUM(내역!B4:D4)",
                "A3=300 =SUM(내역!B5:D5)",
            ],
        );
    }

    /// F3: a running balance looks at the row above it on every row.
    #[test]
    fn a_running_balance_goes_on_from_the_row_above() {
        let out = filled(
            &[(
                "장부",
                &[
                    "A2 이월",
                    "F2 1000",
                    "A3 {{#항목}}{{내용}}",
                    "D3 {{입금}}",
                    "E3 {{출금}}{{/항목}}",
                    "F3 =F2+D3-E3",
                    "A9 끝",
                ],
            )],
            r#"{"항목":[{"내용":"가","입금":100,"출금":0},{"내용":"나","입금":100,"출금":0},{"내용":"다","입금":0,"출금":50}]}"#,
        );
        holds(
            &out,
            1,
            &[
                "F3=1100 =F2+D3-E3",
                "F4=1200 =F3+D4-E4",
                "F5=1150 =F4+D5-E5",
            ],
        );
    }

    /// F5: an array formula of an item row is made for each row, with its own range.
    #[test]
    fn an_array_formula_is_made_for_each_item() {
        let out = filled(
            &[(
                "배열",
                &[
                    "B2 10",
                    "C2 100",
                    "A3 {{#항목}}{{품목}}",
                    "B3 {{가}}",
                    "C3 {{나}}{{/항목}}",
                    r#"F3 <f t="array" ref="F3">SUM(B3:C3*B$2:C$2)</f><v>0</v>"#,
                    "A8 합",
                    "F8 =SUM(F3:F7)",
                ],
            )],
            r#"{"항목":[{"품목":"가","가":1,"나":1},{"품목":"나","가":2,"나":2}]}"#,
        );
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        for f in [
            r#"<f t="array" ref="F3">SUM(B3:C3*B$2:C$2)</f>"#,
            r#"<f t="array" ref="F4">SUM(B4:C4*B$2:C$2)</f>"#,
        ] {
            assert!(sheet.contains(f), "{sheet}");
        }
        // Not worked out here: Excel does it as the file opens.
        holds(&out, 1, &["F3=? =SUM(B3:C3*B$2:C$2)", "F8=? =SUM(F3:F7)"]);
    }

    #[test]
    fn r23_x1_formula_overwritten() {
        // The first one keeps the value the form was saved with.
        let out = filled(
            &[
                (
                    "견적",
                    &["A2 {{표}}", "D3 <f>단가!B2</f><v>100</v>", "D4 =단가!B3"],
                ),
                ("단가", &["B2 100", "B3 200"]),
            ],
            "| 품목 | 수량 |\n|---|---|\n| 가 | 1 |\n| 나 | 1 |",
        );
        holds(&out, 1, &["D3=100 =단가!B2", "D4=200 =단가!B3"]);
    }
    #[test]
    fn r23_x5_short_row_takes_document_value() {
        let form: &[(&str, &[&str])] = &[(
            "명세",
            &[
                "A1 총액",
                "B1 {{금액}}",
                "A3 {{#표}}{{품목}}",
                "B3 {{금액}}{{/표}}",
            ],
        )];
        let out = filled(
            form,
            "```json\n{\"금액\":14000}\n```\n\n| 품목 | 금액 |\n|---|---|\n| 라떼 | 9000 |\n| 쿠키 |\n",
        );
        let got = held(&out, 1);
        assert!(got.iter().any(|g| g == "A4=쿠키"), "setup {got:?}");
        assert!(!got.iter().any(|g| g.starts_with("B4=1")), "{got:?}");
    }

    /// F6: a field an item lacks is empty, not the document's field of that name. F7: a
    /// number with many places is a number.
    #[test]
    fn an_items_missing_field_is_empty_and_long_fractions_are_numbers() {
        let form: &[(&str, &[&str])] = &[(
            "명세",
            &[
                "A1 총액",
                "B1 {{금액}}",
                "A3 {{#항목}}{{품목}}",
                "B3 {{금액}}{{/항목}}",
                "A8 합",
                "B8 =SUM(B3:B7)",
            ],
        )];
        let out = filled(
            form,
            r#"{"금액":14000,"항목":[{"품목":"라떼","금액":9000},{"품목":"쿠키"}]}"#,
        );
        holds(&out, 1, &["B1=14000", "A4=쿠키", "B8=9000 =SUM(B3:B7)"]);
        assert!(!held(&out, 1).iter().any(|c| c.starts_with("B4=1")));
        let out = filled(
            form,
            r#"{"금액":1,"항목":[{"품목":"가","금액":33.333333333333336},{"품목":"나","금액":10}]}"#,
        );
        holds(
            &out,
            1,
            &["B3=33.333333333333336", "B8=43.333333333333336 =SUM(B3:B7)"],
        );
    }

    /// F8: a range down to the sheet's last row is not pushed off it.
    #[test]
    fn a_range_to_the_last_row_stays_on_the_sheet() {
        let out = filled(
            &[
                (
                    "견적",
                    &["A3 {{#항목}}{{품목}}", "D3 {{금액}}{{/항목}}", "A4 끝"],
                ),
                ("요약", &["A1 =SUM(견적!D3:D1048576)"]),
            ],
            r#"{"항목":[{"품목":"가","금액":1},{"품목":"나","금액":2},{"품목":"다","금액":3}]}"#,
        );
        holds(&out, 1, &["A6=끝"]);
        holds(&out, 2, &["A1=6 =SUM(견적!D3:D1048576)"]);
    }

    /// F9: a value shows as it was written: its unit, its places, all its digits.
    #[test]
    fn a_value_shows_as_it_was_written() {
        let out = filled(
            &[(
                "글",
                &["A1 {{합계}}원", "B1 {{달러}}", "A2 {{버전}}", "A3 {{계좌}}"],
            )],
            r#"{"합계":"1,234,000","버전":"1.10","계좌":"110234567890","달러":"$1,200"}"#,
        );
        let shown = &crate::attach::excel_sheets(&out).unwrap()[0].2;
        assert_eq!(shown[0][..2], ["1,234,000원", "$1,200"], "{shown:?}");
        assert_eq!(shown[1][0], "1.10", "{shown:?}");
        assert_eq!(shown[2][0], "110234567890", "{shown:?}");
    }

    /// F10: a column numbered beforehand keeps its numbers.
    #[test]
    fn a_numbered_column_keeps_its_numbers() {
        let mut cells = vec!["A3 1", "B3 {{#항목}}{{품목}}", "C3 {{금액}}{{/항목}}"];
        cells.extend(["A4 2", "A5 3", "A6 4", "A7 5", "A8 합계", "C8 =SUM(C3:C7)"]);
        let out = filled(
            &[("번호", &cells)],
            r#"{"항목":[{"품목":"가","금액":1},{"품목":"나","금액":2},{"품목":"다","금액":3}]}"#,
        );
        holds(
            &out,
            1,
            &["A3=1", "A4=2", "A5=3", "A6=4", "A7=5", "C8=6 =SUM(C3:C7)"],
        );
    }

    /// F11: a sheet that shows the items' cells shows the first ones, not those that were
    /// pushed down.
    #[test]
    fn a_copy_sheet_shows_the_first_items() {
        let items: Vec<String> = ["가", "나", "다", "라", "마"]
            .iter()
            .zip(1..)
            .map(|(p, n)| format!(r#"{{"품목":"{p}","금액":{n}}}"#))
            .collect();
        let out = filled(
            &[
                (
                    "견적",
                    &[
                        "A3 {{#항목}}{{품목}}",
                        "B3 {{금액}}{{/항목}}",
                        "A6 합계",
                        "B6 =SUM(B3:B5)",
                    ],
                ),
                (
                    "사본",
                    &["A1 =견적!A3", "A2 =견적!A4", "A3 =견적!A5", "A4 =견적!B6"],
                ),
            ],
            &format!(r#"{{"항목":[{}]}}"#, items.join(",")),
        );
        holds(
            &out,
            2,
            &[
                "A1=가 =견적!A3",
                "A2=나 =견적!A4",
                "A3=다 =견적!A5",
                "A4=15 =견적!B8",
            ],
        );
    }

    /// V7: a place in a cell whose words have their own look (`<family/>` is no formula).
    /// V9: a value in a formula's quotes brings no control characters into the file.
    #[test]
    fn a_cell_with_its_own_font_is_filled_and_formulas_stay_readable() {
        let rows = r#"<row r="1"><c r="A1" t="inlineStr"><is><r><rPr><family val="2"/></rPr><t>{{이름}}</t></r></is></c><c r="B1" t="str"><f>"비고: {{비고}}"</f><v>x</v></c></row>"#;
        let form = excel_form(rows);
        let text = "{\"이름\":\"한빛\",\"비고\":\"첫\\u0001줄\"}";
        let out = fill("a.xlsx", &form, text, &design()).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sheet.contains("한빛") && !sheet.contains("{{"), "{sheet}");
        assert!(!sheet.contains('\u{1}'), "{sheet:?}");
        well_formed(&sheet).unwrap();
    }

    #[test]
    fn b46_long_words_in_a_formula() {
        let (Ok(form), Ok(out)) = (std::env::var("B46_FORM"), std::env::var("B46_OUT")) else {
            return;
        };
        let form = std::fs::read(form).unwrap();
        for n in [100, 300] {
            let text = format!("{{\"요약\":\"{}\"}}", "가".repeat(n));
            let made = fill("a.xlsx", &form, &text, &design()).unwrap();
            std::fs::write(format!("{out}/form{n}.xlsx"), made).unwrap();
        }
    }
}
