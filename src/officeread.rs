//! Reads the XML of office documents (Word, PowerPoint, Hanword) as text: paragraphs as
//! lines, tables as Markdown tables, and, for Word, its lists, headings and bold words.
//! A table read as one line per cell left nobody able to tell which column a cell was in.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(/?)(?:[A-Za-z0-9]+:)?([A-Za-z0-9]+)[^>]*?(/?)>").unwrap());

/// Most columns one cell is moved or spread over: the number is the file's own, and one of
/// a million would fill a row with empty cells.
const MAX_SPAN: usize = 64;

/// The value of an attribute in a tag, whatever its namespace (`w:val="…"`, `val="…"`).
pub(crate) fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name).map(|i| i + from) {
        let end = i + name.len();
        let starts = tag[..i].ends_with([' ', ':', '\t', '\n', '\r']);
        let after = tag[end..].trim_start();
        if starts && let Some(value) = after.strip_prefix('=') {
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return value[1..].split(quote).next();
        }
        from = end;
    }
    None
}

pub(crate) fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x[0-9A-Fa-f]+|#[0-9]+|[a-z]+);").unwrap());
    ENTITY
        .replace_all(text, |c: &regex::Captures<'_>| {
            let body = &c[1];
            let code = if let Some(hex) = body.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).ok()
            } else if let Some(dec) = body.strip_prefix('#') {
                dec.parse().ok()
            } else {
                None
            };
            match (code.and_then(char::from_u32), body) {
                (Some(ch), _) => ch.to_string(),
                (_, "amp") => "&".to_string(),
                (_, "lt") => "<".to_string(),
                (_, "gt") => ">".to_string(),
                (_, "quot") => "\"".to_string(),
                (_, "apos") => "'".to_string(),
                _ => c[0].to_string(),
            }
        })
        .into_owned()
}

/// One level of a Word list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ListLevel {
    /// `None`: a bullet. Otherwise the number it starts at.
    start: Option<u32>,
}

/// What a Word file's other parts say about its paragraphs.
#[derive(Clone, Debug, Default)]
pub(crate) struct WordMarks {
    /// Heading level by paragraph style (empty: headings are plain lines).
    heads: HashMap<String, u8>,
    /// The list a paragraph style belongs to.
    styled: HashMap<String, (String, usize)>,
    /// List levels by (list, level).
    lists: HashMap<(String, usize), ListLevel>,
    /// Bold words as `**words**`.
    bold: bool,
}

impl WordMarks {
    /// Reads `word/styles.xml` and `word/numbering.xml` (either may be missing). `full`
    /// marks headings and bold words too, for a document that goes back into a node; lists
    /// are always marked.
    pub(crate) fn read(styles: &str, numbering: &str, full: bool) -> Self {
        let mut marks = WordMarks {
            bold: full,
            ..Default::default()
        };
        marks.read_styles(styles, full);
        marks.read_lists(numbering);
        marks
    }

    fn read_styles(&mut self, xml: &str, full: bool) {
        let mut style: Option<String> = None;
        let mut level = 0;
        for tag in TAG.captures_iter(xml) {
            let whole = &tag[0];
            let closing = &tag[1] == "/";
            match (&tag[2], &style) {
                ("style", _) if closing => style = None,
                ("style", _) => {
                    style = attr(whole, "styleId").map(unescape);
                    level = 0;
                }
                ("name", Some(id)) if full => {
                    let name = attr(whole, "val").unwrap_or("").to_ascii_lowercase();
                    let head = match name.strip_prefix("heading ") {
                        Some(n) => n.trim().parse::<u8>().ok().filter(|n| (1..=6).contains(n)),
                        None => (name == "title").then_some(1),
                    };
                    if let Some(head) = head {
                        self.heads.insert(id.clone(), head);
                    }
                }
                ("ilvl", Some(_)) => level = number(whole).unwrap_or(0),
                ("numId", Some(id)) => {
                    if let Some(list) = attr(whole, "val") {
                        self.styled.insert(id.clone(), (list.to_string(), level));
                    }
                }
                _ => {}
            }
        }
    }

    fn read_lists(&mut self, xml: &str) {
        // The definitions first, then the lists that use them.
        let mut kinds: HashMap<(String, usize), ListLevel> = HashMap::new();
        let mut uses: Vec<(String, String)> = Vec::new();
        let mut starts: HashMap<(String, usize), u32> = HashMap::new();
        let (mut definition, mut list) = (None::<String>, None::<String>);
        let mut level = 0;
        for tag in TAG.captures_iter(xml) {
            let whole = &tag[0];
            let closing = &tag[1] == "/";
            match &tag[2] {
                "abstractNum" => {
                    definition = (!closing)
                        .then(|| attr(whole, "abstractNumId").map(str::to_string))
                        .flatten();
                }
                "num" => {
                    list = (!closing)
                        .then(|| attr(whole, "numId").map(str::to_string))
                        .flatten();
                }
                "abstractNumId" if !closing => {
                    if let (Some(list), Some(d)) = (&list, attr(whole, "val")) {
                        uses.push((list.clone(), d.to_string()));
                    }
                }
                "lvl" | "lvlOverride" if !closing => {
                    level = attr(whole, "ilvl")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                }
                "start" if !closing => {
                    if let Some(d) = &definition {
                        let at = kinds
                            .entry((d.clone(), level))
                            .or_insert(ListLevel { start: Some(1) });
                        if at.start.is_some() {
                            at.start = Some(number(whole).unwrap_or(1) as u32);
                        }
                    }
                }
                "startOverride" if !closing => {
                    if let Some(list) = &list {
                        starts.insert((list.clone(), level), number(whole).unwrap_or(1) as u32);
                    }
                }
                "numFmt" if !closing => {
                    let bullet = attr(whole, "val") == Some("bullet");
                    if let Some(d) = &definition {
                        let at = kinds
                            .entry((d.clone(), level))
                            .or_insert(ListLevel { start: Some(1) });
                        at.start = if bullet { None } else { at.start.or(Some(1)) };
                    }
                }
                _ => {}
            }
        }
        for (list, definition) in uses {
            for level in 0..9 {
                if let Some(mut kind) = kinds.get(&(definition.clone(), level)).copied() {
                    if kind.start.is_some()
                        && let Some(n) = starts.get(&(list.clone(), level))
                    {
                        kind.start = Some(*n);
                    }
                    self.lists.insert((list.clone(), level), kind);
                }
            }
        }
    }
}

fn number(tag: &str) -> Option<usize> {
    attr(tag, "val").and_then(|v| v.parse().ok())
}

/// A paragraph being read.
#[derive(Default)]
struct Para {
    /// Words, and whether they are bold.
    pieces: Vec<(String, bool)>,
    style: Option<String>,
    list: Option<(String, usize)>,
    level: usize,
}

/// A table being read: its finished rows, and the row and cell it is in.
#[derive(Default)]
struct TableIn {
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: Option<CellIn>,
    /// A table stood in one of its cells: it lays out a page and is read cell by cell.
    layout: bool,
}

#[derive(Default)]
struct CellIn {
    text: String,
    span: usize,
    /// Hanword leaves out the cells a joined one covers and says which column each is in.
    column: Option<usize>,
}

struct Reader<'m> {
    marks: &'m WordMarks,
    out: String,
    tables: Vec<TableIn>,
    paras: Vec<Para>,
    counts: HashMap<(String, usize), u32>,
    /// The line just made is a plain paragraph's (no heading, no list).
    plain: bool,
    /// The document's last line was one.
    after_plain: bool,
}

impl Reader<'_> {
    /// Where finished text goes: the innermost open cell, else the document.
    fn sink(&mut self) -> &mut String {
        match self.tables.iter_mut().rev().find_map(|t| t.cell.as_mut()) {
            Some(cell) => &mut cell.text,
            None => &mut self.out,
        }
    }

    fn write(&mut self, text: &str, bold: bool) {
        let bold = bold && self.marks.bold;
        match self.paras.last_mut() {
            Some(p) => match p.pieces.last_mut() {
                Some((words, b)) if *b == bold => words.push_str(text),
                _ => p.pieces.push((text.to_string(), bold)),
            },
            None => self.sink().push_str(text),
        }
    }

    /// The paragraph's words so far go out as a line of their own: what comes next stands
    /// inside it (a table, a text box).
    fn flush(&mut self) {
        let Some(para) = self.paras.last_mut() else {
            return;
        };
        if para.pieces.iter().any(|(t, _)| !t.trim().is_empty()) {
            let line = self.line();
            let sink = self.sink();
            sink.push_str(&line);
            sink.push('\n');
        }
    }

    /// The open paragraph's line, with its list or heading mark; its words are taken.
    fn line(&mut self) -> String {
        self.plain = false;
        let Some(para) = self.paras.last_mut() else {
            return String::new();
        };
        let pieces = std::mem::take(&mut para.pieces);
        let style = para.style.clone();
        let list = para.list.take().or_else(|| {
            style
                .as_ref()
                .and_then(|s| self.marks.styled.get(s).cloned())
        });
        let code = style.as_deref() == Some(crate::reportview::CODE_STYLE);
        let head = style.and_then(|s| self.marks.heads.get(&s).copied());
        let empty = pieces.iter().all(|(t, _)| t.trim().is_empty());
        let words = |bold: bool| -> String {
            pieces
                .iter()
                .map(|(t, b)| {
                    let inside = t.trim();
                    if *b && bold && !inside.is_empty() && !inside.contains('\n') {
                        let at = t.find(inside).unwrap_or(0);
                        format!("{}**{inside}**{}", &t[..at], &t[at + inside.len()..])
                    } else {
                        t.clone()
                    }
                })
                .collect()
        };
        if empty {
            return words(false);
        }
        if let Some(head) = head {
            return format!("{} {}", "#".repeat(usize::from(head)), words(false).trim());
        }
        // List 0 is Word's "no list".
        let in_list = list.and_then(|(list, level)| {
            let kind = *self.marks.lists.get(&(list.clone(), level))?;
            Some((list, level, kind))
        });
        let Some((list, level, kind)) = in_list else {
            self.plain = !code;
            return words(true);
        };
        let indent = "  ".repeat(level.min(8));
        let Some(start) = kind.start else {
            return format!("{indent}- {}", words(true).trim_start());
        };
        let count = self
            .counts
            .entry((list.clone(), level))
            .and_modify(|n| *n += 1)
            .or_insert(start);
        let mark = format!("{indent}{count}. ");
        for deeper in level + 1..9 {
            self.counts.remove(&(list.clone(), deeper));
        }
        format!("{mark}{}", words(true).trim_start())
    }

    fn end_table(&mut self) {
        let Some(table) = self.tables.pop() else {
            return;
        };
        let text = table_text(table);
        if let Some(outer) = self.tables.last_mut() {
            outer.layout = true;
        }
        self.sink().push_str(&text);
    }
}

/// A finished table as a Markdown table. One that only lays out a page (a single cell, or
/// tables inside its cells) as its cells one after another.
fn table_text(mut table: TableIn) -> String {
    if !table.row.is_empty() {
        let row = std::mem::take(&mut table.row);
        table.rows.push(row);
    }
    table.rows.retain(|r| !r.is_empty());
    let width = table.rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }
    if table.layout || (table.rows.len() == 1 && width == 1) {
        let mut out = String::new();
        for cell in table.rows.iter().flatten() {
            let cell = cell.trim_end_matches('\n');
            if !cell.trim().is_empty() {
                out.push_str(cell);
                out.push('\n');
            }
        }
        return out;
    }
    let mut out = String::new();
    for (r, row) in table.rows.iter_mut().enumerate() {
        if r == 0 {
            // The rule under the header names as many columns as the widest row has.
            row.resize(width, String::new());
        }
        out.push('|');
        for cell in row.iter() {
            let mut words = cell
                .trim()
                .lines()
                .map(str::trim)
                .collect::<Vec<_>>()
                .join("<br>")
                .replace('|', "\\|");
            // A header is bold already.
            if r == 0
                && let Some(inside) = words
                    .strip_prefix("**")
                    .and_then(|w| w.strip_suffix("**"))
                    .filter(|w| !w.contains("**"))
            {
                words = inside.to_string();
            }
            out.push(' ');
            out.push_str(&words);
            out.push_str(" |");
        }
        out.push('\n');
        if r == 0 {
            out.push('|');
            out.push_str(&"---|".repeat(width));
            out.push('\n');
        }
    }
    out
}

/// The text of a word-processor or slide XML: its `t` elements, paragraphs as lines, tables
/// as Markdown tables.
pub(crate) fn xml_text(xml: &str) -> String {
    marked_text(xml, &WordMarks::default())
}

/// `xml_text` with a Word file's lists, and its headings and bold words when asked for.
pub(crate) fn marked_text(xml: &str, marks: &WordMarks) -> String {
    let mut r = Reader {
        marks,
        out: String::new(),
        tables: Vec::new(),
        paras: Vec::new(),
        counts: HashMap::new(),
        plain: false,
        after_plain: false,
    };
    let mut in_text = false;
    let mut bold = false;
    let mut at = 0;
    // Word writes a text box twice, the second for older programs: open alternatives, and
    // whether each has had the first.
    let mut twice: Vec<bool> = Vec::new();
    let mut older = 0usize;
    for tag in TAG.captures_iter(xml) {
        let whole = tag.get(0).expect("the whole match");
        if older > 0 || (&tag[2] == "Fallback" && twice.last() == Some(&true)) {
            if &tag[2] == "Fallback" && &tag[3] != "/" {
                // One that closes and was never opened: under zero, the rest was left out.
                older = if &tag[1] == "/" {
                    older.saturating_sub(1)
                } else {
                    older + 1
                };
            }
            at = whole.end();
            continue;
        }
        if in_text {
            r.write(&unescape(&xml[at..whole.start()]), bold);
        }
        at = whole.end();
        let closing = &tag[1] == "/";
        let empty = &tag[3] == "/";
        let text = whole.as_str();
        match &tag[2] {
            "AlternateContent" if closing => {
                twice.pop();
            }
            "AlternateContent" if !empty => twice.push(false),
            "Choice" if !closing => {
                if let Some(had) = twice.last_mut() {
                    *had = true;
                }
            }
            "t" => in_text = !closing && !empty,
            "p" if closing => {
                let line = r.line();
                r.paras.pop();
                // Going back into a node, two paragraphs are two: without a blank line
                // between them they read as one (12-22, L15).
                if marks.bold && r.tables.is_empty() && r.paras.is_empty() {
                    if r.plain && r.after_plain {
                        r.out.push('\n');
                    }
                    r.after_plain = r.plain;
                }
                let sink = r.sink();
                sink.push_str(&line);
                sink.push('\n');
            }
            "p" if empty => r.sink().push('\n'),
            "p" => {
                r.flush();
                r.paras.push(Para::default());
            }
            "r" if !closing => bold = false,
            "b" if !closing => {
                bold = !matches!(attr(text, "val"), Some("0" | "false" | "none" | "off"));
            }
            "pStyle" if !closing => {
                if let Some(p) = r.paras.last_mut() {
                    p.style = attr(text, "val").map(unescape);
                }
            }
            "ilvl" if !closing => {
                if let Some(p) = r.paras.last_mut() {
                    p.level = number(text).unwrap_or(0);
                }
            }
            "numId" if !closing => {
                if let Some(p) = r.paras.last_mut() {
                    p.list = attr(text, "val").map(|v| (v.to_string(), p.level));
                }
            }
            "tab" if !closing && !text.contains("pos=") => r.write("\t", bold),
            "br" | "lineBreak" if !closing => r.write("\n", bold),
            "tbl" if closing => {
                r.end_table();
                r.after_plain = false;
            }
            "tbl" if !empty => {
                r.flush();
                r.tables.push(TableIn::default());
            }
            "tr" if closing => {
                if let Some(t) = r.tables.last_mut() {
                    let row = std::mem::take(&mut t.row);
                    t.rows.push(row);
                }
            }
            "tc" if closing => {
                if let Some(t) = r.tables.last_mut()
                    && let Some(cell) = t.cell.take()
                {
                    let column = cell.column.unwrap_or(0).min(MAX_SPAN);
                    while t.row.len() < column {
                        t.row.push(String::new());
                    }
                    t.row.push(cell.text);
                    for _ in 1..cell.span.min(MAX_SPAN) {
                        t.row.push(String::new());
                    }
                }
            }
            "tc" => {
                if let Some(t) = r.tables.last_mut() {
                    if empty {
                        t.row.push(String::new());
                    } else {
                        t.cell = Some(CellIn::default());
                    }
                }
            }
            "gridSpan" if !closing => {
                if let Some(cell) = r.tables.last_mut().and_then(|t| t.cell.as_mut()) {
                    cell.span = number(text).unwrap_or(1);
                }
            }
            "cellAddr" if !closing => {
                if let Some(cell) = r.tables.last_mut().and_then(|t| t.cell.as_mut()) {
                    cell.column = attr(text, "colAddr").and_then(|v| v.parse().ok());
                }
            }
            _ => {}
        }
    }
    // A file cut short: what was read so far is kept.
    while !r.paras.is_empty() {
        let line = r.line();
        r.paras.pop();
        r.sink().push_str(&line);
    }
    while !r.tables.is_empty() {
        if let Some(t) = r.tables.last_mut()
            && let Some(cell) = t.cell.take()
        {
            t.row.push(cell.text);
        }
        r.end_table();
    }
    r.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(text: &str) -> String {
        format!("<w:tc><w:tcPr/><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>")
    }

    /// A text box is in a Word file twice (`mc:Choice`, `mc:Fallback` for older programs):
    /// its words were read twice. One written only the older way is still read.
    #[test]
    fn a_text_box_is_read_once() {
        let words = |w: &str| {
            format!("<w:txbxContent><w:p><w:r><w:t>{w}</w:t></w:r></w:p></w:txbxContent>")
        };
        let both = format!(
            "<w:p><w:r><w:t>앞</w:t></w:r><w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><wps:txbx>{0}</wps:txbx></mc:Choice><mc:Fallback><w:pict><v:textbox>{0}</v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r><w:r><w:t>뒤</w:t></w:r></w:p>",
            words("상자 글")
        );
        let text = xml_text(&both);
        assert_eq!(text.matches("상자 글").count(), 1, "{text}");
        assert!(text.contains('앞') && text.contains('뒤'), "{text}");
        let older = format!(
            "<w:p><w:r><mc:AlternateContent><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></w:r></w:p>",
            words("옛 상자")
        );
        assert!(xml_text(&older).contains("옛 상자"));
        // B19: a closing one with no start left out all that came after it.
        let odd = format!(
            "<mc:AlternateContent><mc:Choice/></mc:Fallback></mc:AlternateContent>{}",
            words("그 뒤 글")
        );
        assert!(xml_text(&odd).contains("그 뒤 글"));
    }

    /// R1 (OFFICE_FORMS 12-20): a Word table read as one line per cell; nobody could tell
    /// which column a cell was in.
    #[test]
    fn a_word_table_is_read_as_a_table() {
        let row = |cells: &[&str]| {
            format!(
                "<w:tr>{}</w:tr>",
                cells.iter().map(|c| cell(c)).collect::<String>()
            )
        };
        let doc = format!(
            "<w:p><w:r><w:t>앞 글</w:t></w:r></w:p><w:tbl><w:tblPr/>{}{}{}</w:tbl><w:p/><w:p><w:r><w:t>뒤 글</w:t></w:r></w:p>",
            row(&["메뉴", "가격"]),
            row(&["라떼", "4,500원"]),
            row(&["A|B", ""]),
        );
        let text = xml_text(&doc);
        assert_eq!(
            text,
            "앞 글\n| 메뉴 | 가격 |\n|---|---|\n| 라떼 | 4,500원 |\n| A\\|B |  |\n\n뒤 글\n"
        );
        // And back into cells, bar and all.
        let rows = crate::filegen::first_table(&text).unwrap();
        assert_eq!(rows[1], ["라떼", "4,500원"]);
        assert_eq!(rows[2], ["A|B", ""]);
    }

    #[test]
    fn joined_cells_keep_the_columns_after_them() {
        // Word: one cell over two columns, then a third column.
        let doc = "<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:r><w:t>합친 칸</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>셋째</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>3</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
        assert_eq!(
            xml_text(doc),
            "| 합친 칸 |  | 셋째 |\n|---|---|---|\n| 1 | 2 | 3 |\n"
        );
        // Hanword: the row under a cell joined downwards has no cell for that column.
        let hangul = "<hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>구분</hp:t></hp:run></hp:p></hp:subList><hp:cellAddr colAddr=\"0\" rowAddr=\"0\"/></hp:tc><hp:tc><hp:subList><hp:p><hp:run><hp:t>값</hp:t></hp:run></hp:p></hp:subList><hp:cellAddr colAddr=\"1\" rowAddr=\"0\"/></hp:tc></hp:tr><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>7</hp:t></hp:run></hp:p></hp:subList><hp:cellAddr colAddr=\"1\" rowAddr=\"1\"/></hp:tc></hp:tr></hp:tbl>";
        assert_eq!(xml_text(hangul), "| 구분 | 값 |\n|---|---|\n|  | 7 |\n");
        // A made-up width does not fill the memory.
        let huge = doc.replace("w:val=\"2\"", "w:val=\"900000000\"");
        assert!(xml_text(&huge).len() < 2_000);
        let far = hangul.replace("colAddr=\"1\"", "colAddr=\"900000000\"");
        assert!(xml_text(&far).len() < 2_000);
    }

    /// A one-cell box is a page's layout, and so is a table that holds tables: their words
    /// stay lines, the inner table a table.
    #[test]
    fn layout_tables_are_read_cell_by_cell() {
        let boxed = format!("<w:tbl><w:tr>{}</w:tr></w:tbl>", cell("상자 글"));
        assert_eq!(xml_text(&boxed), "상자 글\n");
        let inner = format!(
            "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("a"),
            cell("b"),
            cell("1"),
            cell("2")
        );
        let outer = format!(
            "<w:tbl><w:tr>{}<w:tc><w:p><w:r><w:t>설명</w:t></w:r></w:p>{inner}<w:p/></w:tc></w:tr></w:tbl>",
            cell("구역")
        );
        assert_eq!(
            xml_text(&outer),
            "구역\n설명\n| a | b |\n|---|---|\n| 1 | 2 |\n"
        );
    }

    #[test]
    fn word_lists_headings_and_bold_come_back() {
        let styles = r#"<w:styles><w:style w:styleId="1"><w:name w:val="heading 1"/></w:style><w:style w:styleId="a3"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style></w:styles>"#;
        let numbering = r#"<w:numbering><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num></w:numbering>"#;
        let item = |list: u8, level: u8, text: &str| {
            format!(
                "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{list}\"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
            )
        };
        let doc = format!(
            "<w:p><w:pPr><w:pStyle w:val=\"1\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>제목</w:t></w:r></w:p>{}{}{}{}{}<w:p><w:pPr><w:pStyle w:val=\"a3\"/></w:pPr><w:r><w:t>양식 목록</w:t></w:r></w:p><w:p><w:r><w:t xml:space=\"preserve\">앞 </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>굵</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">게 </w:t></w:r><w:r><w:rPr><w:b w:val=\"0\"/></w:rPr><w:t>뒤</w:t></w:r></w:p>",
            item(1, 0, "점"),
            item(1, 1, "안쪽"),
            item(2, 0, "하나"),
            item(2, 0, "둘"),
            item(3, 0, "다섯"),
        );
        let full = WordMarks::read(styles, numbering, true);
        assert_eq!(
            marked_text(&doc, &full),
            "# 제목\n- 점\n  - 안쪽\n1. 하나\n2. 둘\n5. 다섯\n- 양식 목록\n앞 **굵게** 뒤\n"
        );
        // For the model and the knowledge index: lists marked, words as they are.
        let plain = WordMarks::read(styles, numbering, false);
        assert_eq!(
            marked_text(&doc, &plain),
            "제목\n- 점\n  - 안쪽\n1. 하나\n2. 둘\n5. 다섯\n- 양식 목록\n앞 굵게 뒤\n"
        );
    }

    #[test]
    fn a_file_cut_short_keeps_what_was_read() {
        let cut = format!("<w:tbl><w:tr>{}<w:tc><w:p><w:r><w:t>반", cell("가"));
        let text = xml_text(&format!("{cut}</w:t>"));
        assert!(text.contains("가") && text.contains("반"), "{text}");
        assert_eq!(attr("<w:x w:val='3' val2=\"4\"/>", "val"), Some("3"));
        assert_eq!(attr("<w:x interval=\"9\"/>", "val"), None);
    }
}
