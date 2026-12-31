//! Turns a node's text into the file its name asks for: real Word, Excel, PowerPoint, Hanword,
//! PDF and web files from markdown, tables or JSON, and the text itself for anything else.
use crate::i18n::{Lang, t};
use crate::node::CellAlign;
use crate::reportdesign::{Design, hex};
use std::io::Write as _;
use std::path::Path;
use std::sync::LazyLock;

/// What a text is made of, read as markdown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Block {
    Heading(u8, String),
    Bullet(String),
    Numbered(String),
    Table(Vec<Vec<String>>),
    Code(Vec<String>),
    Para(String),
    Rule,
}

/// The file's content for its extension. `title` names documents with no heading of their own;
/// `lang` is the screen's language, for the names the app gives (sheets, continued slides);
/// `design` the report design the settings hold, so a file from the canvas looks like one
/// from the AI window.
pub fn render(
    lang: Lang,
    path: &Path,
    text: &str,
    title: &str,
    design: &Design,
) -> Result<Vec<u8>, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "docx" => crate::reportview::document_docx(text, design),
        "xlsx" => xlsx(lang, text, design),
        "pptx" => pptx(lang, text, title, design),
        "hwpx" => hwpx(text, design),
        "pdf" => pdf(text, title, design),
        "html" | "htm" => Ok(html_file(text, title, design).into_bytes()),
        "rtf" => Ok(rtf(text).into_bytes()),
        "csv" => Ok(delimited(lang, text, ',', true).into_bytes()),
        "tsv" => Ok(delimited(lang, text, '\t', false).into_bytes()),
        "json" => Ok(json(lang, text).into_bytes()),
        "txt" | "md" | "markdown" | "log" | "" => Ok(text.as_bytes().to_vec()),
        // Source and data files: a model wraps these in a code fence.
        _ => Ok(unfenced(text).into_bytes()),
    }
}

/// `render` for a text that may hold outside words (an AI answer about web pages): a web
/// page is always laid out by the app, under its safety policy. A code fence of HTML in
/// the answer became the whole file, the report dropped and its scripts able to run.
pub fn render_as_text(
    lang: Lang,
    path: &Path,
    text: &str,
    title: &str,
    design: &Design,
) -> Result<Vec<u8>, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        // Every page a browser opens and runs scripts in: an `.xhtml` or `.svg` the model
        // wrote ran its `<script>` as well as an `.html` did.
        "html" | "htm" | "xhtml" | "xht" | "shtml" | "mht" | "mhtml" => {
            Ok(html_page(text, title, design).into_bytes())
        }
        "svg" => Ok(svg_page(text, title).into_bytes()),
        _ => render(lang, path, text, title, design),
    }
}

/// The text as a picture of its lines: a browser shows it, and nothing in it runs.
fn svg_page(text: &str, title: &str) -> String {
    let lines: Vec<&str> = text.lines().take(2_000).collect();
    let height = 40 + 22 * lines.len().max(1);
    let body: String = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            format!(
                "<text x=\"16\" y=\"{}\" xml:space=\"preserve\">{}</text>\n",
                32 + 22 * i,
                xml(l)
            )
        })
        .collect();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"900\" height=\"{height}\" font-family=\"Malgun Gothic, sans-serif\" font-size=\"15\"><title>{}</title><rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n{body}</svg>\n",
        xml(title)
    )
}

/// The inside of a text's only code fence, or the text.
fn unfenced(text: &str) -> String {
    let mut found: Vec<String> = Vec::new();
    let mut open: Option<Vec<&str>> = None;
    for line in text.lines() {
        if turns_code(open.is_some(), line) {
            match open.take() {
                Some(lines) => found.push(lines.join("\n")),
                None => open = Some(Vec::new()),
            }
        } else if let Some(lines) = open.as_mut() {
            lines.push(line);
        }
    }
    if open.is_none() && found.len() == 1 {
        found.remove(0)
    } else {
        text.trim().to_string()
    }
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let rest = line[level..].strip_prefix(' ')?;
    (1..=6).contains(&level).then(|| (level as u8, rest.trim()))
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*'))
}

pub(crate) fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.contains('|') && t.chars().all(|c| "|-: \t".contains(c))
}

/// A table row's cells. `\|` is a bar inside a cell.
pub(crate) fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut out = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                out.last_mut().unwrap().push('|');
            }
            '|' => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// A block and where it stands in the text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub(crate) block: Block,
    /// The lines it covers.
    pub(crate) lines: std::ops::Range<usize>,
    /// How far in its first line starts, in spaces: a list inside a list.
    pub(crate) indent: usize,
    /// A table's columns as its rule line aligns them (`---:` right).
    pub(crate) aligns: Vec<CellAlign>,
}

pub(crate) fn blocks(text: &str) -> Vec<Block> {
    placed(text).into_iter().map(|p| p.block).collect()
}

/// A rule line's alignments, one per column.
fn rule_aligns(rule: &str) -> Vec<CellAlign> {
    cells(rule)
        .iter()
        .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) if c.len() > 1 => CellAlign::Center,
            (_, true) => CellAlign::Right,
            (true, false) => CellAlign::Left,
            (false, false) => CellAlign::Auto,
        })
        .collect()
}

/// A paragraph's lines as they are to be read. A model breaks a line where it means one: a
/// speaker's turn, "To:" under "From:" (a transcript saved as a Word file was one paragraph,
/// 12-24). Only a text wrapped at a column (a mail, a README), which breaks inside its
/// sentences where the next word did not fit, is put together again.
fn unwrapped(lines: &[String]) -> String {
    let wide = |s: &str| -> usize { s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum() };
    let edge = lines.iter().map(|l| wide(l)).max().unwrap_or(0);
    let at_edge = |pair: &[String]| {
        let next = pair[1].split_whitespace().next().unwrap_or("");
        wide(&pair[0]) + 1 + wide(next) > edge
    };
    let ends = |line: &String| {
        line.trim_end_matches(|c| "*_`\"'”’」』)]）".contains(c))
            .ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '：', '…'])
    };
    // "이영희: 네" after a long turn is a turn of its own, not the end of the one before.
    let turn = |line: &String| {
        let Some(at) = line.find([':', '：']) else {
            return false;
        };
        let (who, said) = line.split_at(at);
        let who = who.trim();
        !who.is_empty()
            && wide(who) <= 20
            && who.split_whitespace().count() <= 3
            && !who.contains(['.', ',', '?', '!', '(', ')'])
            && (said.starts_with('：') || said.len() == 1 || said[1..].starts_with(' '))
    };
    let wrapped = (60..=120).contains(&edge)
        && !lines[1..].iter().any(turn)
        && lines.windows(2).all(at_edge)
        && !lines.iter().rev().skip(1).all(ends);
    lines.join(if wrapped { " " } else { "\n" })
}

/// A paragraph's lines one by one, bold that runs over a line break kept on both sides.
fn para_lines(text: &str) -> Vec<String> {
    let bolds = |s: &str| code_kept(s).matches("**").count();
    let bold = bolds(text).is_multiple_of(2);
    let mut open = false;
    text.split('\n')
        .map(|line| {
            let before = if open { "**" } else { "" };
            open ^= bold && bolds(line) % 2 == 1;
            format!("{before}{line}{}", if open { "**" } else { "" })
        })
        .collect()
}

/// Whether a line opens a code block. "```npm install```" holds its code itself: read as an
/// opening, its words were gone and all after it was code.
pub(crate) fn opens_code(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("```") && !line.trim_start_matches('`').contains('`')
}

/// Whether a line opens a code block, or closes the one it is in.
pub(crate) fn turns_code(inside: bool, line: &str) -> bool {
    if inside {
        line.trim_start().starts_with("```")
    } else {
        opens_code(line)
    }
}

/// `blocks`, each with the lines it came from.
pub(crate) fn placed(text: &str) -> Vec<Placed> {
    /// Ends the paragraph being gathered; `at` is the line after it.
    fn flush(para: &mut Vec<String>, at: usize, out: &mut Vec<Placed>) {
        if !para.is_empty() {
            out.push(Placed {
                block: Block::Para(unwrapped(para)),
                lines: at - para.len()..at,
                indent: 0,
                aligns: Vec::new(),
            });
            para.clear();
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut para = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        let from = i;
        let indent: usize = line
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        let mut aligns = Vec::new();
        let block = if opens_code(t) {
            i += 1;
            let mut code = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push(lines[i].to_string());
                i += 1;
            }
            Block::Code(code)
        } else if t.is_empty() {
            flush(&mut para, i, &mut out);
            i += 1;
            continue;
        } else if let Some((level, head)) = heading(t) {
            Block::Heading(level, head.to_string())
        } else if is_rule(t) {
            Block::Rule
        } else if t.starts_with('|') && lines.get(i + 1).is_some_and(|l| is_table_rule(l)) {
            aligns = rule_aligns(lines[i + 1]);
            let mut rows = vec![cells(t)];
            i += 1;
            while lines
                .get(i + 1)
                .is_some_and(|l| l.trim_start().starts_with('|'))
            {
                i += 1;
                rows.push(cells(lines[i]));
            }
            Block::Table(rows)
        } else if let Some(rest) = ["- ", "* ", "+ ", "• "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
        {
            Block::Bullet(rest.trim().to_string())
        } else if t.split_once(". ").is_some_and(|(n, _)| {
            !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())
        }) {
            Block::Numbered(t.to_string())
        } else {
            para.push(t.to_string());
            i += 1;
            continue;
        };
        flush(&mut para, from, &mut out);
        i = (i + 1).min(lines.len());
        out.push(Placed {
            block,
            lines: from..i,
            indent,
            aligns,
        });
    }
    flush(&mut para, lines.len(), &mut out);
    out
}

/// A table cell's words, its line breaks (`<br>`) as line breaks and its inline markdown
/// taken off.
pub(crate) fn cell_words(cell: &str) -> String {
    broken_lines(&plain(cell))
}

/// `<br>`, `<br/>` and `<br />` as line breaks.
pub(crate) fn broken_lines(text: &str) -> String {
    text.replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
}

/// Stand-ins for `*` and `[` inside code (private use characters, which no text has).
const CODE_STAR: char = '\u{E0F0}';
const CODE_BRACKET: char = '\u{E0F1}';

/// `text` with the signs inside its `code` set aside: there `a**2` is no bold.
fn code_kept(text: &str) -> std::borrow::Cow<'_, str> {
    static CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"```[^`]+```|``[^`]+``|`[^`]+`").unwrap());
    CODE.replace_all(text, |c: &regex::Captures<'_>| {
        c[0].replace('*', CODE_STAR.encode_utf8(&mut [0; 4]))
            .replace('[', CODE_BRACKET.encode_utf8(&mut [0; 4]))
    })
}

/// Text with its inline markdown read: (words, bold) pieces.
pub(crate) fn runs(text: &str) -> Vec<(String, bool)> {
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\[([^\]]+)\]\(([^)]+)\)").unwrap());
    let back = |s: &str| s.replace(CODE_STAR, "*").replace(CODE_BRACKET, "[");
    let linked = LINK
        .replace_all(&code_kept(text), "$1 ($2)")
        .replace('`', "");
    let pieces: Vec<&str> = linked.split("**").collect();
    if pieces.len().is_multiple_of(2) {
        return vec![(back(&linked), false)];
    }
    pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.is_empty())
        .map(|(i, p)| (back(p), i % 2 == 1))
        .collect()
}

pub(crate) fn plain(text: &str) -> String {
    runs(text).into_iter().map(|(t, _)| t).collect()
}

/// Text safe inside XML: characters XML 1.0 cannot hold are dropped.
pub(crate) fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

fn zipped<B: AsRef<[u8]>>(parts: &[(String, B)]) -> Result<Vec<u8>, String> {
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in parts {
        // Hanword reads the `mimetype` entry raw, as EPUB readers do.
        let method = if name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        out.start_file(
            name.as_str(),
            zip::write::SimpleFileOptions::default().compression_method(method),
        )
        .map_err(|e| format!("파일 만들기 실패: {e}"))?;
        out.write_all(body.as_ref())
            .map_err(|e| format!("파일 만들기 실패: {e}"))?;
    }
    out.finish()
        .map(|c| c.into_inner())
        .map_err(|e| format!("파일 만들기 실패: {e}"))
}

fn part(name: &str, body: impl Into<String>) -> (String, String) {
    (name.to_string(), body.into())
}

// ── Word ────────────────────────────────────────────────────────

/// The lists of a Word file: list 1 is the bullets, list `2 + i` the numbered list that
/// starts at `starts[i].0` on level `starts[i].1`. `mark` is the bullets' colour.
fn numbering_xml(ns: &str, starts: &[(u32, usize)], mark: &str) -> String {
    let level = |i: usize, format: &str, text: &str, run: &str| {
        let left = 360 + 360 * i;
        format!(
            "<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"300\"/></w:pPr><w:rPr>{run}</w:rPr></w:lvl>"
        )
    };
    let bullets: String = (0..9)
        .map(|i| {
            let color = format!("<w:color w:val=\"{mark}\"/>");
            level(i, "bullet", ["•", "–", "▪"][i % 3], &color)
        })
        .collect();
    let numbers: String = (0..9)
        .map(|i| level(i, "decimal", &format!("%{}.", i + 1), ""))
        .collect();
    let lists: String = starts
        .iter()
        .enumerate()
        .map(|(i, (start, at))| {
            format!(
                "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"{at}\"><w:startOverride w:val=\"{start}\"/></w:lvlOverride></w:num>",
                i + 2
            )
        })
        .collect();
    format!(
        "{XML_HEAD}<w:numbering {ns}><w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{bullets}</w:abstractNum><w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"multilevel\"/>{numbers}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>{lists}</w:numbering>"
    )
}

/// A Word file around `body` (the inside of `<w:body>`): its styles in the design, its
/// lists (see `numbering_xml`), the page number at the foot of each page, and a
/// relationship per external link (`links[i]` is `rIdL{i}`). `margin` is the page margin
/// in twips.
pub(crate) fn word_package(
    body: &str,
    links: &[String],
    margin: u32,
    design: &Design,
    starts: &[(u32, usize)],
    charts: &[crate::charts::WordChart],
) -> Result<Vec<u8>, String> {
    let font = design.typeface.word();
    let half = |pt: f32| (pt * 2.0).round().max(8.0) as u32;
    let size = half(design.body_pt);
    let (h1, h2, h3) = (half(design.title_pt * 0.9), size + 9, size + 5);
    let mark = hex(design.mark);
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let style = |id: &str, name: &str, props: &str, run: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:pPr>{props}</w:pPr><w:rPr>{run}</w:rPr></w:style>"
        )
    };
    let styles = format!(
        "{XML_HEAD}<w:styles {ns}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\"/><w:sz w:val=\"{size}\"/><w:lang w:eastAsia=\"ko-KR\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:autoSpaceDE w:val=\"0\"/><w:autoSpaceDN w:val=\"0\"/><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>{}{}{}{}{}</w:styles>",
        style(
            "Heading1",
            "heading 1",
            "<w:keepNext/><w:spacing w:before=\"240\"/><w:outlineLvl w:val=\"0\"/>",
            &format!("<w:b/><w:color w:val=\"{mark}\"/><w:sz w:val=\"{h1}\"/>")
        ),
        style(
            "Heading2",
            "heading 2",
            "<w:keepNext/><w:spacing w:before=\"200\"/><w:outlineLvl w:val=\"1\"/>",
            &format!("<w:b/><w:color w:val=\"{mark}\"/><w:sz w:val=\"{h2}\"/>")
        ),
        style(
            "Heading3",
            "heading 3",
            "<w:keepNext/><w:spacing w:before=\"160\"/><w:outlineLvl w:val=\"2\"/>",
            &format!("<w:b/><w:color w:val=\"{mark}\"/><w:sz w:val=\"{h3}\"/>")
        ),
        style("ListBullet", "List Bullet", "<w:contextualSpacing/>", ""),
        style(
            "Code",
            "Code",
            "<w:spacing w:after=\"0\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F2F2\"/>",
            "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/><w:sz w:val=\"20\"/>"
        ),
    );
    let parts = vec![
        part(
            "[Content_Types].xml",
            format!(
                "{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>{}</Types>",
                if charts.is_empty() {
                    String::new()
                } else {
                    let chart = |n: usize| format!("<Override PartName=\"/word/charts/chart{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>");
                    let book = "<Default Extension=\"xlsx\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\"/>";
                    book.to_string() + &(0..charts.len()).map(chart).collect::<String>()
                }
            ),
        ),
        part(
            "_rels/.rels",
            format!(
                "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            ),
        ),
        part(
            "word/_rels/document.xml.rels",
            format!(
                "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>{}</Relationships>",
                links
                    .iter()
                    .enumerate()
                    .map(|(i, url)| format!(
                        "<Relationship Id=\"rIdL{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                        xml(url)
                    ))
                    .chain((0..charts.len()).map(|n| format!(
                        "<Relationship Id=\"rIdC{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"charts/chart{n}.xml\"/>"
                    )))
                    .collect::<String>()
            ),
        ),
        part("word/styles.xml", styles),
        part("word/numbering.xml", numbering_xml(ns, starts, &mark)),
        part(
            "word/footer1.xml",
            format!(
                "{XML_HEAD}<w:ftr {ns}><w:p><w:pPr><w:spacing w:after=\"0\"/><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:color w:val=\"666666\"/><w:sz w:val=\"18\"/></w:rPr><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:rPr><w:color w:val=\"666666\"/><w:sz w:val=\"18\"/></w:rPr><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p></w:ftr>"
            ),
        ),
        part(
            "word/document.xml",
            format!(
                "{XML_HEAD}<w:document {ns}><w:body>{body}<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rId3\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"{margin}\" w:right=\"{margin}\" w:bottom=\"{margin}\" w:left=\"{margin}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
            ),
        ),
    ];
    let mut parts: Vec<(String, Vec<u8>)> = (parts.into_iter())
        .map(|(name, text)| (name, text.into_bytes()))
        .collect();
    for (n, chart) in charts.iter().enumerate() {
        let book = format!("word/embeddings/chart{n}.xlsx");
        let link = format!(
            "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/package\" Target=\"../embeddings/chart{n}.xlsx\"/></Relationships>"
        );
        let file = |name: &str| format!("word/charts/{name}");
        parts.push((
            file(&format!("chart{n}.xml")),
            chart.xml.clone().into_bytes(),
        ));
        parts.push((file(&format!("_rels/chart{n}.xml.rels")), link.into_bytes()));
        parts.push((book, chart.book.clone()));
    }
    zipped(&parts)
}

// ── Tables: Excel, CSV, TSV ─────────────────────────────────────

/// One sheet: its name, rows, and whether the first row is a header.
#[derive(Default)]
struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
    header: bool,
    /// Joined cells: `[r0, c0, r1, c1]`.
    merges: Vec<[usize; 4]>,
    /// Where each column's words sit; the columns past its end are `Auto`.
    aligns: Vec<CellAlign>,
    /// Cells with a colour of their own.
    fills: Vec<(usize, usize, [u8; 3])>,
    /// Cells whose words sit elsewhere than their column's.
    sides: Vec<crate::node::CellSide>,
    /// The answer's words beside its tables: a data node does not read it as a table.
    words: bool,
}

/// What marks such a sheet in its XML. Excel keeps a sheet's code name when it saves.
pub(crate) const WORDS_SHEET: &str = "codeName=\"SymphonyWords\"";

/// JSON with the whole numbers past 64 bits and the long fractions in it as words: read as
/// numbers they came out as others (`12345678901234567890123` as `1.2345678901234568e22`;
/// 12-23, x8). The rest of the text is as it was.
pub(crate) fn long_numbers_as_words(text: &str) -> std::borrow::Cow<'_, str> {
    static LONG: LazyLock<regex::Regex> = LazyLock::new(|| {
        // A string, or a number of 18 digits or more where a value stands.
        regex::Regex::new(
            r#""(?:[^"\\]|\\.)*"|([:\[,]\s*)(-?(?:\d{18,}(?:\.\d+)?|\d+\.\d{17,}))(\s*[,\]}])"#,
        )
        .unwrap()
    });
    // Two in a row share the comma between them.
    let once = |t: &str| -> Option<String> {
        let new = LONG.replace_all(t, |c: &regex::Captures| match c.get(2) {
            Some(n) if n.as_str().parse::<i64>().is_err() => {
                format!("{}\"{}\"{}", &c[1], n.as_str(), &c[3])
            }
            _ => c[0].to_string(),
        });
        (new != t).then(|| new.into_owned())
    };
    match once(text) {
        Some(first) => once(&first).unwrap_or(first).into(),
        None => text.into(),
    }
}

fn json_cell(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Rows from a JSON array of objects or arrays, or from an object's fields.
fn json_rows(text: &str) -> Option<Vec<Vec<String>>> {
    let value: serde_json::Value = serde_json::from_str(&long_numbers_as_words(text)).ok()?;
    match &value {
        serde_json::Value::Array(items)
            if items.iter().all(|i| i.is_object()) && !items.is_empty() =>
        {
            let mut keys: Vec<String> = Vec::new();
            for item in items {
                for key in item.as_object()?.keys() {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
            // The parser sorts keys; columns stay in the order the text has them.
            keys.sort_by_key(|k| text.find(&format!("\"{k}\"")).unwrap_or(usize::MAX));
            let mut rows = vec![keys.clone()];
            for item in items {
                rows.push(keys.iter().map(|k| json_cell(&item[k.as_str()])).collect());
            }
            Some(rows)
        }
        serde_json::Value::Array(items)
            if items.iter().all(|i| i.is_array()) && !items.is_empty() =>
        {
            Some(
                items
                    .iter()
                    .map(|i| i.as_array().unwrap().iter().map(json_cell).collect())
                    .collect(),
            )
        }
        serde_json::Value::Object(map) => Some(
            std::iter::once(vec!["항목".to_string(), "값".to_string()])
                .chain(map.iter().map(|(k, v)| vec![k.clone(), json_cell(v)]))
                .collect(),
        ),
        _ => None,
    }
}

/// Comma-separated text with `"…"` quoting, line breaks inside quotes too (read line by
/// line, one such cell and the rows were no table; 12-22, N17).
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("one row at least");
        let cell = row.last_mut().expect("one cell at least");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(String::new()),
            '\n' if !quoted => rows.push(vec![String::new()]),
            _ => cell.push(c),
        }
    }
    for cell in rows.iter_mut().flatten() {
        *cell = cell.trim().to_string();
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

/// Rows when every line has the same number (two or more) of tab- or comma-separated cells.
fn delimited_rows(text: &str) -> Option<Vec<Vec<String>>> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() < 2 {
        return None;
    }
    let same = |rows: Vec<Vec<String>>| {
        (rows.len() >= 2 && rows[0].len() >= 2 && rows.iter().all(|r| r.len() == rows[0].len()))
            .then_some(rows)
    };
    same(
        lines
            .iter()
            .map(|l| l.split('\t').map(|c| c.trim().to_string()).collect())
            .collect(),
    )
    .or_else(|| same(csv_rows(text)))
    // A quote that is one of the words (`5" 모니터,10`) and never closes.
    .or_else(|| same(lines.iter().flat_map(|l| csv_rows(l)).collect()))
}

/// The tables of text in rows: the whole of it, or several parted by blank rows as the app
/// writes them. Saved again, two tables came out as one (12-24, B3).
fn delimited_tables(text: &str) -> Vec<Vec<Vec<String>>> {
    for sep in ['\t', ','] {
        let records = crate::node::parse_delimited(text, sep);
        let tables = crate::dataprof::tables_of(&records);
        if tables.len() < 2 {
            continue;
        }
        let found: Vec<Vec<Vec<String>>> = tables
            .iter()
            .filter(|rows| {
                let wide = records[rows[0]].len();
                rows.len() >= 2 && wide >= 2 && rows.iter().all(|&r| records[r].len() == wide)
            })
            .map(|rows| {
                let filled = |r: &Vec<String>| r.iter().rposition(|c| !c.trim().is_empty());
                // Excel writes every row as wide as the widest table's.
                let wide = rows
                    .iter()
                    .filter_map(|&r| filled(&records[r]))
                    .max()
                    .map_or(1, |i| i + 1);
                rows.iter()
                    .map(|&r| {
                        records[r][..wide]
                            .iter()
                            .map(|c| c.trim().to_string())
                            .collect()
                    })
                    .collect()
            })
            .collect();
        if found.len() == tables.len() {
            return found;
        }
    }
    delimited_rows(text).into_iter().collect()
}

fn sheets(lang: Lang, text: &str) -> Vec<Sheet> {
    let inner = unfenced(text);
    let parsed = placed(text);
    // An answer with tables of its own is a report, a code block of JSON in it a part: the
    // block took the whole workbook and the tables were gone (12-22, V3).
    let report = parsed.iter().any(|p| matches!(p.block, Block::Table(_)));
    if !report && let Some(rows) = json_rows(&inner) {
        return vec![Sheet {
            name: t(lang, "데이터").to_string(),
            rows,
            header: true,
            ..Default::default()
        }];
    }
    let mut out = Vec::new();
    let mut heading_text = None;
    let mut rest = Vec::new();
    for p in &parsed {
        match &p.block {
            Block::Heading(_, t) => {
                heading_text = Some(plain(t));
                rest.push(vec![plain(t)]);
            }
            Block::Table(rows) => out.push(Sheet {
                name: heading_text.take().unwrap_or_else(|| {
                    t(lang, "표 {n}").replace("{n}", &(out.len() + 1).to_string())
                }),
                rows: rows
                    .iter()
                    .map(|r| r.iter().map(|c| cell_words(c)).collect())
                    .collect(),
                header: true,
                aligns: p.aligns.clone(),
                ..Default::default()
            }),
            Block::Bullet(t) | Block::Numbered(t) => rest.push(vec![plain(t)]),
            Block::Para(t) => rest.extend(plain(t).split('\n').map(|l| vec![l.to_string()])),
            Block::Code(lines) => rest.extend(lines.iter().map(|l| vec![l.clone()])),
            Block::Rule => {}
        }
    }
    if out.is_empty() {
        let tables = delimited_tables(&inner);
        if !tables.is_empty() {
            let many = tables.len() > 1;
            return tables
                .into_iter()
                .enumerate()
                .map(|(i, rows)| Sheet {
                    name: match many {
                        true => t(lang, "표 {n}").replace("{n}", &(i + 1).to_string()),
                        false => t(lang, "데이터").to_string(),
                    },
                    rows,
                    header: true,
                    ..Default::default()
                })
                .collect();
        }
        return vec![Sheet {
            name: t(lang, "내용").to_string(),
            rows: rest,
            ..Default::default()
        }];
    }
    // Words around the tables are kept, on a sheet of their own.
    let headings = parsed
        .iter()
        .filter(|p| matches!(p.block, Block::Heading(..)))
        .count();
    if rest.len() > headings {
        out.push(Sheet {
            name: t(lang, "본문").to_string(),
            rows: rest,
            words: true,
            ..Default::default()
        });
    }
    out
}

fn is_number(cell: &str) -> bool {
    static NUMBER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^-?(0|[1-9]\d{0,14})(\.\d+)?$").unwrap());
    NUMBER.is_match(cell)
}

pub(crate) fn column_name(mut index: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            return name;
        }
        index = index / 26 - 1;
    }
}

fn sheet_names(sheets: &[Sheet]) -> Vec<String> {
    let mut used: Vec<String> = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        let clean: String = sheet
            .name
            .chars()
            .filter(|c| !"[]:*?/\\'".contains(*c) && !c.is_control())
            // Excel counts an emoji as two, and takes 31.
            .scan(0, |units, c| {
                *units += c.len_utf16();
                (*units <= 25).then_some(c)
            })
            .collect();
        let base = if clean.trim().is_empty() {
            format!("Sheet{}", i + 1)
        } else {
            clean.trim().to_string()
        };
        let mut name = base.clone();
        let mut n = 2;
        while used.iter().any(|u| u.to_lowercase() == name.to_lowercase()) {
            name = format!("{base} {n}");
            n += 1;
        }
        used.push(name);
    }
    used
}

/// How a cell looks past its number format: where its words sit, and its own colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellLook {
    /// One of the workbook's first styles (`BASE_STYLES`).
    base: usize,
    align: CellAlign,
    fill: Option<[u8; 3]>,
}

/// The styles a workbook's cells name: the first ones are always there, the rest as the
/// cells ask for them.
#[derive(Default)]
struct Styles {
    looks: Vec<CellLook>,
    fills: Vec<[u8; 3]>,
}

impl Styles {
    fn of(&mut self, base: usize, align: CellAlign, fill: Option<[u8; 3]>) -> usize {
        if align == CellAlign::Auto && fill.is_none() {
            return base;
        }
        let look = CellLook { base, align, fill };
        if let Some(rgb) = fill
            && !self.fills.contains(&rgb)
        {
            self.fills.push(rgb);
        }
        let at = self
            .looks
            .iter()
            .position(|l| *l == look)
            .unwrap_or_else(|| {
                self.looks.push(look);
                self.looks.len() - 1
            });
        BASE_STYLES + at
    }
}

fn sheet_xml(sheet: &Sheet, styles: &mut Styles, stripes: bool) -> String {
    // A column of numbers as people write them (`1,234`, `4,000원`, `₩3,000`, `7.5%`, a
    // date) goes in as values with their format, so Excel adds them up: written as words,
    // 10 of 12 such cells summed to nothing (OFFICE_FORMS 12-20, 1.3). Each cell by
    // itself, as it shows the same either way: one `-` or `미정` made its whole column
    // words, and the sum 0.
    let start = usize::from(sheet.header);
    let cols = sheet
        .rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .min(SHEET_MAX.1);
    // One by one in the list, 5,000 coloured cells were looked through for every cell.
    let mut fills = std::collections::HashMap::new();
    for (r, c, rgb) in &sheet.fills {
        fills.entry((*r, *c)).or_insert(*rgb);
    }
    // The columns that hold mostly values: their headers sit over them.
    let valued: Vec<bool> = (0..cols)
        .map(|c| {
            let (mut filled, mut values) = (0usize, 0usize);
            for cell in sheet.rows.iter().skip(start).filter_map(|r| r.get(c)) {
                filled += usize::from(!cell.trim().is_empty());
                values += usize::from(xlsx_value(cell).is_some());
            }
            values * 2 > filled
        })
        .collect();
    let mut widths: Vec<usize> = Vec::new();
    let mut body = String::new();
    for (r, row) in sheet.rows.iter().take(SHEET_MAX.0).enumerate() {
        body.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, cell) in row.iter().take(SHEET_MAX.1).enumerate() {
            if widths.len() <= c {
                widths.push(0);
            }
            let shown: usize = cell
                .chars()
                .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                .sum();
            widths[c] = widths[c].max(shown);
            let at = format!("{}{}", column_name(c), r + 1);
            let head = sheet.header && r == 0;
            let long = sheet.words && shown > MAX_COLUMN - 2;
            let base = match (head, cell.contains('\n') || long) {
                (true, false) => 1,
                (true, true) => WRAP_HEAD_STYLE,
                (false, true) => WRAP_STYLE,
                (false, false) => 0,
            };
            let own = sheet
                .sides
                .binary_search_by_key(&(r, c), |s| (s.r, s.c))
                .ok()
                .map(|i| sheet.sides[i].align);
            let of_column = sheet.aligns.get(c).copied().unwrap_or_default();
            let align = match own.unwrap_or(of_column) {
                // Excel sets values to the right: their header goes with them.
                CellAlign::Auto if head && valued.get(c) == Some(&true) => CellAlign::Right,
                align => align,
            };
            let fill = fills.get(&(r, c)).copied();
            // Only as Excel shows it as written.
            let value = (!head).then(|| xlsx_value(cell)).flatten();
            let style = styles.of(value.map_or(base, |(_, s)| s), align, fill);
            let style = if style == 0 {
                String::new()
            } else {
                format!(" s=\"{style}\"")
            };
            if let Some((v, _)) = value {
                body.push_str(&format!("<c r=\"{at}\"{style}><v>{v}</v></c>"));
            } else if cell.is_empty() {
                // An empty cell is written only for its look: a header's fill runs on.
                if head || fill.is_some() {
                    body.push_str(&format!("<c r=\"{at}\"{style}/>"));
                }
            } else {
                // An inline string is text to Excel, so a cell starting with `=` is no formula.
                body.push_str(&format!(
                    "<c r=\"{at}\"{style} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml(&in_a_cell(cell))
                ));
            }
        }
        body.push_str("</row>");
    }
    let cols: String = widths
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let width = (*w + 2).clamp(8, MAX_COLUMN);
            format!(
                "<col min=\"{0}\" max=\"{0}\" width=\"{width}\" customWidth=\"1\"/>",
                i + 1
            )
        })
        .collect();
    let cols = if cols.is_empty() {
        String::new()
    } else {
        format!("<cols>{cols}</cols>")
    };
    let merged: String = sheet
        .merges
        .iter()
        .map(|[r0, c0, r1, c1]| {
            format!(
                "<mergeCell ref=\"{}{}:{}{}\"/>",
                column_name(*c0),
                r0 + 1,
                column_name(*c1),
                r1 + 1
            )
        })
        .collect();
    let merged = if merged.is_empty() {
        String::new()
    } else {
        format!(
            "<mergeCells count=\"{}\">{merged}</mergeCells>",
            sheet.merges.len()
        )
    };
    let rows = sheet.rows.len().min(SHEET_MAX.0);
    let marked = if sheet.words {
        format!("<sheetPr {WORDS_SHEET}/>")
    } else {
        String::new()
    };
    let (mut views, mut filter, mut banded) = (String::new(), String::new(), String::new());
    if let Some(range) = filter_range(sheet) {
        // The header stays on screen; one joined downwards stays whole.
        let split = sheet
            .merges
            .iter()
            .filter(|m| m[0] == 0)
            .map(|m| m[2] + 1)
            .max()
            .unwrap_or(1);
        views = format!(
            "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"{split}\" topLeftCell=\"A{0}\" activePane=\"bottomLeft\" state=\"frozen\"/><selection pane=\"bottomLeft\"/></sheetView></sheetViews>",
            split + 1
        );
        filter = format!("<autoFilter ref=\"{range}\"/>");
    }
    // Stripes by row number, not a fill per cell: they stay stripes after a sort. Cells
    // with colours of their own would lose them under a stripe.
    if stripes && !sheet.words && sheet.fills.is_empty() && rows > start + 1 && !widths.is_empty() {
        banded = format!(
            "<conditionalFormatting sqref=\"A{}:{}{rows}\"><cfRule type=\"expression\" dxfId=\"0\" priority=\"1\"><formula>MOD(ROW()-{start},2)=0</formula></cfRule></conditionalFormatting>",
            start + 1,
            column_name(widths.len() - 1),
        );
    }
    format!(
        "{XML_HEAD}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{marked}{views}{cols}<sheetData>{body}</sheetData>{filter}{merged}{banded}</worksheet>"
    )
}

/// The rows and columns an Excel sheet holds at most.
pub(crate) const SHEET_MAX: (usize, usize) = (1_048_576, 16_384);

/// What one Excel cell holds at most, as Excel counts: an emoji is two. A file with more in
/// a cell does not open.
pub(crate) const CELL_UNITS: usize = 32_767;

/// Words cut to what a cell holds, the cut marked.
fn in_a_cell(words: &str) -> std::borrow::Cow<'_, str> {
    if words.encode_utf16().count() <= CELL_UNITS {
        return words.into();
    }
    let mut left = CELL_UNITS - 1;
    let end = words
        .char_indices()
        .find(|(_, c)| match left.checked_sub(c.len_utf16()) {
            Some(n) => {
                left = n;
                false
            }
            None => true,
        })
        .map_or(words.len(), |(i, _)| i);
    format!("{}…", &words[..end]).into()
}

/// The widest a column is made, in characters.
const MAX_COLUMN: usize = 60;

/// The cells a sheet's filter covers (`A1:C9`): its table, when it has a header and rows.
fn filter_range(sheet: &Sheet) -> Option<String> {
    let cols = sheet.rows.iter().map(Vec::len).max()?.min(SHEET_MAX.1);
    let rows = sheet.rows.len().min(SHEET_MAX.0);
    (sheet.header && cols > 0 && rows > 1).then(|| format!("A1:{}{rows}", column_name(cols - 1)))
}

/// The formats a number cell can take, as (style index, number format id, format code;
/// empty for Excel's own). Style 0 is plain and 1 the bold header.
const NUMBER_STYLES: [(usize, u32, &str); 29] = [
    (2, 3, ""),
    (3, 4, ""),
    (4, 9, ""),
    (5, 164, "0.0%"),
    (6, 10, ""),
    (7, 165, "#,##0\"원\""),
    (8, 166, "#,##0.00\"원\""),
    (9, 167, "\"₩\"#,##0"),
    (10, 168, "\"$\"#,##0"),
    (11, 169, "\"$\"#,##0.00"),
    (12, 170, "yyyy-mm-dd"),
    (13, 2, ""),
    (14, 1, ""),
    (15, 171, "0.0"),
    (16, 172, "#,##0.0"),
    (17, 173, "0.000"),
    (18, 174, "#,##0.000"),
    (19, 175, "0.0000"),
    (20, 176, "#,##0.0000"),
    (21, 177, "#,##0.0\"원\""),
    (22, 178, "\"₩\"#,##0.00"),
    (23, 179, "\"$\"#,##0.0"),
    (24, 180, "0.000%"),
    (25, 181, "\"₩\"#,##0.0"),
    // More decimals than the ones above have: as many as the number has.
    (26, 182, "#,##0.0#########"),
    (27, 183, "#,##0.0#########\"원\""),
    (28, 184, "\"₩\"#,##0.0#########"),
    (29, 185, "\"$\"#,##0.0#########"),
    (30, 186, "0.0#########%"),
];

/// The style of a body cell with a line break in it (wrapped, or Excel shows one line),
/// and of such a header cell (bold too).
const WRAP_STYLE: usize = NUMBER_STYLES.len() + 2;
const WRAP_HEAD_STYLE: usize = NUMBER_STYLES.len() + 3;
/// The styles every workbook has: the plain cell, the header, the number formats, and the
/// two wrapped ones.
const BASE_STYLES: usize = NUMBER_STYLES.len() + 4;

/// The number written in a cell (`1,234.5`, `4,000원`, `₩3,000`, `12.3%`) and whether it is
/// a percent (0.123): for a company form's cell, which shows it in its own format. `None`
/// for what `xlsx_value` keeps as words too: a code with a leading zero, a card number.
#[cfg(test)]
pub(crate) fn number_in(cell: &str) -> Option<(f64, bool)> {
    let n = written_number(cell.trim())?;
    Some((n.value, n.suffix == Some("%")))
}

/// A number and how it is written.
pub(crate) struct Written<'a> {
    pub(crate) value: f64,
    /// `₩`, `$`.
    pub(crate) prefix: Option<&'a str>,
    /// `%`, `원`.
    pub(crate) suffix: Option<&'a str>,
    int: String,
    frac: &'a str,
    grouped: bool,
}

impl Written<'_> {
    /// The number format that shows it as written, with its currency. `None` where Excel's
    /// General does.
    pub(crate) fn format(&self) -> Option<String> {
        let unit = self.prefix.is_some() || self.suffix.is_some();
        let general = !unit
            && !self.grouped
            && self.int.len() <= 11
            && (!self.frac.ends_with('0') || self.frac.len() > 6);
        if general {
            return None;
        }
        let mut code = String::new();
        if let Some(p) = self.prefix {
            code.push_str(&format!("\"{p}\""));
        }
        code.push_str(if self.grouped { "#,##0" } else { "0" });
        if !self.frac.is_empty() {
            code.push('.');
            code.push_str(&"0".repeat(self.frac.len().min(15)));
        }
        if let Some(s) = self.suffix {
            code.push_str(&format!("\"{s}\""));
        }
        Some(code)
    }
}

/// The number `t` is, if it is one. `None` for what `xlsx_value` keeps as words too: a code
/// with a leading zero, more digits than Excel keeps (a card number).
pub(crate) fn written_number(t: &str) -> Option<Written<'_>> {
    static NUMBER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^([+-]?)(₩|\$)?([+-]?)(\d{1,3}(?:,\d{3})+|\d+)(?:\.(\d+))?(%|원)?$")
            .unwrap()
    });
    // `△1,000`, `(1,000)`: words in the sheet, its total was short of them (12-26, A8).
    let loss = crate::dataprof::accounting_minus(t);
    let (money, t) = loss.unwrap_or(("", t));
    // Before the sign: only the two the formats of the workbook have.
    if !matches!(money, "" | "₩" | "$") {
        return None;
    }
    let caps = NUMBER.captures(t)?;
    let (sign_a, sign_b) = (&caps[1], &caps[3]);
    if (!sign_a.is_empty() && !sign_b.is_empty()) || crate::dataprof::dialled(t) {
        return None;
    }
    if loss.is_some() && !(sign_a.is_empty() && sign_b.is_empty()) {
        return None;
    }
    let suffix = caps.get(6).map(|m| m.as_str());
    let int = caps[4].replace(',', "");
    let frac = caps.get(5).map_or("", |m| m.as_str());
    if int.len() > 1 && int.starts_with('0') {
        return None;
    }
    // Past 15 digits Excel drops the rest: a card number is words. What is dropped of a
    // fraction is no loss, and `33.333333333333336` left a total without it (12-22, F7).
    let digits = int.trim_start_matches('0').len();
    if digits > 15 || (frac.trim_end_matches('0').is_empty() && digits + frac.len() > 15) {
        return None;
    }
    let mut value: f64 = format!("{int}.{}", if frac.is_empty() { "0" } else { frac })
        .parse()
        .ok()?;
    if loss.is_some() || sign_a == "-" || sign_b == "-" {
        value = -value;
    }
    if suffix == Some("%") {
        value /= 100.0;
    }
    Some(Written {
        value,
        prefix: Some(money)
            .filter(|m| !m.is_empty())
            .or(caps.get(2).map(|m| m.as_str())),
        suffix,
        int,
        frac,
        grouped: caps[4].contains(','),
    })
}

/// A cell as Excel's value and the style that shows it as written: `1,234` → 1234 with
/// `#,##0`, `7.5%` → 0.075 with `0.0%`, `4,000원`, `₩3,000`, `$1.50`, `2026-01-05` → day
/// 46027. `None` keeps it as words: a code with a leading zero (`007`), more digits than
/// Excel keeps (a card number), a formula, anything else.
pub(crate) fn xlsx_value(cell: &str) -> Option<(f64, usize)> {
    let t = cell.trim();
    if let Some(day) = ["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d"]
        .iter()
        .find_map(|f| chrono::NaiveDate::parse_from_str(t, f).ok())
        .filter(|_| t.len() == 10)
    {
        let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?;
        let day = (day - base).num_days();
        // Excel's 1900 has a 29th of February: a day before March came out a day off.
        return (day >= 61).then_some((day as f64, 12));
    }
    let Written {
        value,
        prefix,
        suffix,
        int,
        frac,
        grouped,
    } = written_number(t)?;
    // Only where a format shows it as written: `1,200.5` under `#,##0.00` showed
    // `1,200.50`. As many decimals as it has, up to four: `5.0` and `1,200.5` stayed words,
    // and a total was short of them (12-22, V1).
    let style = match (prefix, suffix, frac.len()) {
        (None, Some("%"), 0) => 4,
        (None, Some("%"), 1) => 5,
        (None, Some("%"), 2) => 6,
        (None, Some("%"), 3) => 24,
        // `1,333.33333`, `12.3456%`: as words a total was short of them (12-23, x6). A last
        // zero no format shows.
        (_, _, n) if n > 2 && frac.ends_with('0') && (prefix.is_some() || suffix.is_some()) => {
            return None;
        }
        (None, Some("%"), _) => 30,
        (None, Some(_), 0) => 7,
        (None, Some(_), 1) => 21,
        (None, Some(_), 2) => 8,
        (None, Some(_), _) => 27,
        (Some("₩"), None, 0) => 9,
        (Some("₩"), None, 1) => 25,
        (Some("₩"), None, 2) => 22,
        (Some("₩"), None, _) => 28,
        (Some("$"), None, 0) => 10,
        (Some("$"), None, 1) => 23,
        (Some("$"), None, 2) => 11,
        (Some("$"), None, _) => 29,
        (None, None, 0) if grouped => 2,
        (None, None, 1) if grouped => 16,
        (None, None, 2) if grouped => 3,
        (None, None, 3) if grouped => 18,
        (None, None, 4) if grouped => 20,
        (None, None, _) if grouped && !frac.ends_with('0') => 26,
        (None, None, _) if grouped => return None,
        // Excel's General shows 11 characters: a longer number turned to `1.23457E+11`.
        (None, None, 0) if int.len() > 11 => 14,
        (None, None, 0) => 0,
        // General drops a last zero (`1.50` showed `1.5`).
        (None, None, n) if !frac.ends_with('0') && int.len() + n <= 10 => 0,
        (None, None, 1) => 15,
        (None, None, 2) => 13,
        (None, None, 3) => 17,
        (None, None, 4) => 19,
        // A fraction longer than a cell shows (`33.333333333333336`): the cell holds it all.
        (None, None, _) if !frac.ends_with('0') => 0,
        _ => return None,
    };
    Some((value, style))
}

/// The workbook's styles: the plain cell, the header in the design's colours, the number
/// formats, and the looks its cells asked for.
fn styles_xml(styles: &Styles, design: &Design) -> String {
    let custom: Vec<String> = NUMBER_STYLES
        .iter()
        .filter(|(_, _, code)| !code.is_empty())
        .map(|(_, id, code)| format!("<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", xml(code)))
        .collect();
    let format_cell = |look: CellLook| {
        let head = look.base == 1 || look.base == WRAP_HEAD_STYLE;
        let wrap = look.base == WRAP_STYLE || look.base == WRAP_HEAD_STYLE;
        let number = NUMBER_STYLES
            .iter()
            .find(|(s, _, _)| *s == look.base)
            .map_or(0, |(_, id, _)| *id);
        let own = look
            .fill
            .and_then(|rgb| styles.fills.iter().position(|f| *f == rgb));
        // Fills 0 and 1 are Excel's own; 2 is the header's.
        let fill = match own {
            Some(i) => i + 3,
            None if head => 2,
            None => 0,
        };
        let sideways = match look.align {
            CellAlign::Auto => "",
            CellAlign::Left => " horizontal=\"left\"",
            CellAlign::Center => " horizontal=\"center\"",
            CellAlign::Right => " horizontal=\"right\"",
        };
        let align = match (wrap, sideways) {
            (false, "") => String::new(),
            (true, side) => format!("<alignment{side} vertical=\"top\" wrapText=\"1\"/>"),
            (false, side) => format!("<alignment{side}/>"),
        };
        // A header coloured by hand on the canvas keeps dark words: the design's header
        // words may be white.
        let font = match (head, own) {
            (true, None) => 1,
            (true, Some(_)) => 2,
            (false, _) => 0,
        };
        format!(
            "<xf numFmtId=\"{number}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{}\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\">{align}</xf>",
            u8::from(head)
        )
    };
    let cells: String = (0..BASE_STYLES)
        .map(|base| CellLook {
            base,
            align: CellAlign::Auto,
            fill: None,
        })
        .chain(styles.looks.iter().copied())
        .map(format_cell)
        .collect();
    let solid = |rgb: [u8; 3]| {
        format!(
            "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{0}\"/><bgColor rgb=\"FF{0}\"/></patternFill></fill>",
            hex(rgb)
        )
    };
    let fills: String = std::iter::once(design.header)
        .chain(styles.fills.iter().copied())
        .map(solid)
        .collect();
    let font = |props: &str| {
        format!(
            "<font>{props}<name val=\"{}\"/></font>",
            design.typeface.word()
        )
    };
    let line = |side: &str, style: &str, rgb: [u8; 3]| {
        format!(
            "<{side} style=\"{style}\"><color rgb=\"FF{}\"/></{side}>",
            hex(rgb)
        )
    };
    format!(
        "{XML_HEAD}<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><numFmts count=\"{}\">{}</numFmts><fonts count=\"3\">{}{}{}</fonts><fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>{fills}</fills><borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border>{}{}{}{}<diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">{cells}</cellXfs><dxfs count=\"1\"><dxf>{}</dxf></dxfs></styleSheet>",
        custom.len(),
        custom.join(""),
        font("<sz val=\"11\"/>"),
        font(&format!(
            "<b/><sz val=\"11\"/><color rgb=\"FF{}\"/>",
            hex(design.header_text)
        )),
        font("<b/><sz val=\"11\"/>"),
        styles.fills.len() + 3,
        line("left", "thin", design.line),
        line("right", "thin", design.line),
        line("top", "thin", design.line),
        line("bottom", "medium", design.mark),
        BASE_STYLES + styles.looks.len(),
        solid(design.stripe),
    )
}

fn xlsx(lang: Lang, text: &str, design: &Design) -> Result<Vec<u8>, String> {
    workbook(&sheets(lang, text), design)
}

/// A canvas table as a workbook of one sheet: its header in the design's colours, its
/// joined cells joined, its cells' own colours and alignments, its numbers as values.
pub(crate) fn xlsx_of_table(
    lang: Lang,
    table: &crate::node::NoteTable,
    design: &Design,
) -> Result<Vec<u8>, String> {
    workbook(
        &[Sheet {
            name: t(lang, "표").to_string(),
            rows: table.rows.iter().map(|r| r.to_vec()).collect(),
            header: table.header,
            merges: table.merges.iter().map(|m| m.range()).collect(),
            aligns: table.aligns.clone(),
            fills: table.fills.iter().map(|f| (f.r, f.c, f.rgb)).collect(),
            sides: table.sides.clone(),
            words: false,
        }],
        design,
    )
}

/// A workbook of one plain sheet, `Sheet1`: the numbers behind a chart.
pub(crate) fn plain_book(rows: Vec<Vec<String>>) -> Result<Vec<u8>, String> {
    let sheet = Sheet {
        name: "Sheet1".to_string(),
        rows,
        ..Sheet::default()
    };
    workbook(&[sheet], &crate::reportdesign::Preset::Auto.design())
}

/// The first Markdown table in a text (an AI answer), its cells as plain words: `**` taken
/// off, a link as its words and address, a `<br>` a line break.
pub(crate) fn first_table(text: &str) -> Option<Vec<Vec<String>>> {
    blocks(text).into_iter().find_map(|b| match b {
        Block::Table(rows) if !rows.is_empty() => Some(
            rows.iter()
                .map(|r| r.iter().map(|c| cell_words(c)).collect())
                .collect(),
        ),
        _ => None,
    })
}

fn workbook(sheets: &[Sheet], design: &Design) -> Result<Vec<u8>, String> {
    let names = sheet_names(sheets);
    let mut styles = Styles::default();
    let mut filters = String::new();
    let mut types = String::new();
    let mut listed = String::new();
    let mut rels = String::new();
    let mut parts = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!("<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"));
        listed.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>",
            xml(&names[i])
        ));
        rels.push_str(&format!("<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"));
        if let Some(range) = filter_range(sheet) {
            // Excel keeps a filter's range under this name too.
            filters.push_str(&format!(
                "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"{i}\" hidden=\"1\">'{}'!{}</definedName>",
                xml(&names[i]),
                fixed_range(&range)
            ));
        }
        parts.push(part(
            &format!("xl/worksheets/sheet{n}.xml"),
            sheet_xml(sheet, &mut styles, design.stripes),
        ));
    }
    let styles_id = sheets.len() + 1;
    let filters = if filters.is_empty() {
        filters
    } else {
        format!("<definedNames>{filters}</definedNames>")
    };
    parts.push(part("[Content_Types].xml", format!("{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{types}</Types>")));
    parts.push(part("_rels/.rels", format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")));
    parts.push(part("xl/workbook.xml", format!("{XML_HEAD}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><bookViews><workbookView/></bookViews><sheets>{listed}</sheets>{filters}</workbook>")));
    parts.push(part("xl/_rels/workbook.xml.rels", format!("{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}<Relationship Id=\"rId{styles_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>")));
    parts.push(part("xl/styles.xml", styles_xml(&styles, design)));
    zipped(&parts)
}

/// `A1:C9` as `$A$1:$C$9`.
fn fixed_range(range: &str) -> String {
    range
        .split(':')
        .map(|cell| {
            let letters = cell.trim_end_matches(|c: char| c.is_ascii_digit());
            format!("${letters}${}", &cell[letters.len()..])
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// A spreadsheet runs a cell that starts like a formula, so it is written as text. Every
/// CSV and TSV the app writes goes through this (results tables, node files); an `.xlsx`
/// writes its text cells as inline strings, which Excel never runs.
pub(crate) fn safe_cell(cell: &str) -> String {
    // `-` by itself is how a table says "none", and no formula. A cell that has the mark
    // already gets another, or reading the file back would take its own off.
    let marked = cell.starts_with('\'');
    let start = cell.trim_start_matches('\'');
    if start.starts_with(['=', '+', '-', '@', '\t', '\r'])
        && (marked || (cell != "-" && !plain_number(cell)))
    {
        format!("'{cell}")
    } else {
        cell.to_string()
    }
}

/// A signed number as people write it (`-1,234`, `-3.5%`, `+5`): a spreadsheet reads it as
/// the number, and it holds no formula. Marked as text, a column of them turned to words
/// with a `'` in front. `- 항목` keeps the mark: read as typed, it is a formula (`#NAME?`).
///
/// With its unit too (`-4,000원`, `-$3.50`): the mark left them out of the total (12-23, x4).
fn plain_number(cell: &str) -> bool {
    static NUMBER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[+-]?[₩$]?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?(%|원)?$").unwrap()
    });
    // Not a telephone number: a spreadsheet reads `+821012345678` as an amount and its `+` is
    // gone. The app takes its own mark off when it reads the file back (12-24, B2).
    !crate::dataprof::dialled(cell) && (is_number(cell) || NUMBER.is_match(cell))
}

#[cfg(test)]
mod safe_cell_tests {
    /// F9: a signed number as people write it is a number, not text with a `'` in front;
    /// what a spreadsheet would read as a formula is still marked.
    #[test]
    fn signed_numbers_are_not_marked_but_formulas_are() {
        for cell in [
            "-1,234",
            "-3.5%",
            "+5",
            "-0.25",
            "+1,000,000.5",
            "-12",
            "-",
            "-4,000원",
            "-₩1,200",
            "-$3.50",
            "+15000000",
            "+15000000000",
        ] {
            assert_eq!(super::safe_cell(cell), cell, "a number was marked");
        }
        for cell in [
            "- 항목",
            "=1+1",
            "-1+2",
            "+82 10 1234 5678",
            // Read as a number, the `+` is lost.
            "+821012345678",
            "+82212345000",
            "-4,000원+1",
            "-1,23",
            "@SUM(A1)",
            "-2+3+cmd|' /C calc'!A0",
        ] {
            assert_eq!(super::safe_cell(cell), format!("'{cell}"), "not marked");
        }
        // The app reads its own mark back off, whatever was in the cell (12-24, B2).
        for cell in [
            "=1+1",
            "- 항목",
            "'=1+1",
            "''-x",
            "'quoted'",
            "가",
            "+821012345678",
        ] {
            let mut back = super::safe_cell(cell);
            crate::dataprof::unmark(&mut back);
            assert_eq!(back, cell);
        }
    }
}

/// Delimited text kept as written, but each field a spreadsheet would run as a formula
/// made text (`safe_cell`). A `.csv` of ragged rows is no table to rebuild, and was
/// saved raw: a model's `=HYPERLINK(…)` line opened in Excel as a live formula.
fn guard_fields(text: &str, separator: char) -> String {
    let quoting = separator == ',';
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    loop {
        // A field starts here: a quoted one first (CSV), then up to the separator.
        let mut quoted = false;
        if quoting && let Some(body) = rest.strip_prefix('"') {
            quoted = true;
            let bytes = body.as_bytes();
            let mut close = body.len();
            let mut at = 0;
            while let Some(i) = body[at..].find('"').map(|i| i + at) {
                if bytes.get(i + 1) == Some(&b'"') {
                    at = i + 2;
                } else {
                    close = i;
                    break;
                }
            }
            let inside = &body[..close];
            out.push('"');
            let value = inside.replace("\"\"", "\"");
            if safe_cell(value.trim_start()) != value.trim_start() {
                out.push('\'');
            }
            out.push_str(inside);
            rest = &body[close..];
            if let Some(after) = rest.strip_prefix('"') {
                out.push('"');
                rest = after;
            }
        }
        let end = rest.find([separator, '\n', '\r']).unwrap_or(rest.len());
        let plain = &rest[..end];
        if !quoted && safe_cell(plain.trim_start()) != plain.trim_start() {
            out.push('\'');
        }
        out.push_str(plain);
        rest = &rest[end..];
        let Some(next) = rest.chars().next() else {
            return out;
        };
        out.push(next);
        rest = &rest[next.len_utf8()..];
    }
}

fn delimited(lang: Lang, text: &str, separator: char, excel_bom: bool) -> String {
    let inner = unfenced(text);
    let found = sheets(lang, text);
    let tables: Vec<&Sheet> = found.iter().filter(|s| s.header).collect();
    if tables.is_empty() {
        // Text that is no table, already in the shape asked for or not, stays as written,
        // its formula-like fields made text.
        return format!(
            "{}{}",
            if excel_bom { "\u{FEFF}" } else { "" },
            guard_fields(&inner, separator)
        );
    }
    let mut out = String::from(if excel_bom { "\u{FEFF}" } else { "" });
    // Every table, two blank lines between them: only the first was saved, and nothing said
    // the others were not (12-22, V4). `dataprof` reads each as one again (12-23, x3).
    let blank = [vec![String::new()], vec![String::new()]];
    let rows = tables.iter().enumerate().flat_map(|(i, table)| {
        let gap: &[Vec<String>] = if i > 0 { &blank } else { &[] };
        gap.iter().chain(&table.rows)
    });
    for row in rows {
        let line: Vec<String> = row
            .iter()
            .map(|cell| {
                let cell = safe_cell(cell);
                if separator == '\t' {
                    let cell = cell.replace(['\t', '\n', '\r'], " ");
                    // One that starts with a quote opens a quoted field, which took the
                    // cells after it in.
                    if cell.starts_with('"') {
                        format!("\"{}\"", cell.replace('"', "\"\""))
                    } else {
                        cell
                    }
                } else if cell.contains([',', '"', '\n', '\r']) {
                    format!("\"{}\"", cell.replace('"', "\"\""))
                } else {
                    cell
                }
            })
            .collect();
        out.push_str(&line.join(&separator.to_string()));
        out.push_str("\r\n");
    }
    out
}

/// `names`, one said again with a number: under one name JSON keeps the last value only.
fn distinct<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for said in names {
        let mut name = said.clone();
        let mut n = 2;
        while out.contains(&name) {
            name = format!("{said} ({n})");
            n += 1;
        }
        out.push(name);
    }
    out
}

/// A table's rows as a JSON array of objects, its lines `pad` in. Written by hand so the
/// fields keep the table's column order.
fn json_array(table: &Sheet, pad: &str) -> String {
    let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let keys = distinct(table.rows[0].iter());
    let objects: Vec<String> = table.rows[1..]
        .iter()
        .map(|row| {
            let fields: Vec<String> = keys
                .iter()
                .zip(row)
                .map(|(k, v)| format!("{pad}    {}: {}", quoted(k), quoted(v)))
                .collect();
            format!("{pad}  {{\n{}\n{pad}  }}", fields.join(",\n"))
        })
        .collect();
    format!("[\n{}\n{pad}]", objects.join(",\n"))
}

fn json(lang: Lang, text: &str) -> String {
    let inner = unfenced(text);
    // Valid JSON is kept as written: parsing and printing it would sort its keys.
    if serde_json::from_str::<serde_json::Value>(&inner).is_ok() {
        return inner;
    }
    let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let found = sheets(lang, text);
    let tables: Vec<&Sheet> = found
        .iter()
        .filter(|s| s.header && s.rows.len() > 1)
        .collect();
    match tables.as_slice() {
        [] => format!("{{\n  \"text\": {}\n}}", quoted(text.trim())),
        [one] => json_array(one, ""),
        // Each by its name: only the first was saved, and nothing said there were more
        // (12-24, B4).
        many => {
            let names = distinct(many.iter().map(|table| &table.name));
            let parts: Vec<String> = names
                .iter()
                .zip(many)
                .map(|(name, table)| format!("  {}: {}", quoted(name), json_array(table, "  ")))
                .collect();
            format!("{{\n{}\n}}", parts.join(",\n"))
        }
    }
}

// ── PowerPoint ──────────────────────────────────────────────────

struct Slide {
    title: String,
    parts: Vec<OnSlide>,
}

enum OnSlide {
    Line(SlideLine),
    Table(Vec<Vec<String>>, Vec<CellAlign>),
}

struct SlideLine {
    /// Its words with their `**`.
    text: String,
    kind: LineKind,
    /// A list in a list.
    level: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    Words,
    Heading,
    Code,
    Bullet,
    /// The number the text has.
    Number(u32),
}

/// A slide's text and table area, in EMU, and the height a line of text takes there.
const SLIDE_X: u32 = 838_200;
const SLIDE_Y: u32 = 1_825_625;
const SLIDE_W: u32 = 10_515_600;
const SLIDE_H: u32 = 4_351_338;
const LINE_H: u32 = SLIDE_H / 9;
/// Between a slide's text and its table.
const SLIDE_GAP: u32 = 120_000;

fn line_height(text: &str) -> u32 {
    const LINE_CHARS: usize = 46;
    (1 + plain(text).chars().count() / LINE_CHARS) as u32 * LINE_H
}

/// A slide table's letters, in points: smaller with more columns.
fn table_points(cols: usize) -> u32 {
    match cols {
        0..=5 => 14,
        6..=8 => 12,
        _ => 10,
    }
}

/// A slide table's column widths, by how long their words run.
fn slide_columns(rows: &[Vec<String>]) -> Vec<u32> {
    let words: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| cell_words(c)).collect())
        .collect();
    // In twips (635 EMU).
    crate::reportview::column_widths(&words, (SLIDE_W / 635) as f32)
        .into_iter()
        .map(|w| w as u32 * 635)
        .collect()
}

/// How high a table row comes out: its fullest cell's lines.
fn row_height(row: &[String], widths: &[u32]) -> u32 {
    let letter = table_points(widths.len()) * 12_700;
    let lines = row
        .iter()
        .zip(widths)
        .map(|(cell, w)| {
            let room = w.saturating_sub(190_000).max(letter);
            cell_words(cell)
                .lines()
                .map(|l| {
                    let long: u32 = l
                        .chars()
                        .map(|c| {
                            if c.is_ascii() {
                                letter * 11 / 20
                            } else {
                                letter
                            }
                        })
                        .fold(0, u32::saturating_add);
                    1 + long.saturating_sub(1) / room
                })
                .sum::<u32>()
                .max(1)
        })
        .max()
        .unwrap_or(1);
    lines.min(100) * letter * 6 / 5 + 130_000
}

impl OnSlide {
    fn height(&self) -> u32 {
        match self {
            OnSlide::Line(l) => line_height(&l.text),
            OnSlide::Table(rows, _) => {
                let widths = slide_columns(rows);
                rows.iter().map(|r| row_height(r, &widths)).sum::<u32>() + SLIDE_GAP
            }
        }
    }
}

/// Slides from a text: one per heading, continuing when it would not fit (the continued
/// title in the screen's language `lang`; a table's header again).
fn slides(lang: Lang, text: &str, title: &str) -> Vec<Slide> {
    let more = t(lang, "{title} (계속)");
    let (before, after) = more.split_once("{title}").unwrap_or(("", ""));
    let mut out = vec![Slide {
        title: title.to_string(),
        parts: Vec::new(),
    }];
    let mut titled = false;
    let used = |out: &[Slide]| -> u32 {
        out.last()
            .map_or(0, |s| s.parts.iter().map(OnSlide::height).sum())
    };
    let go_on = |out: &mut Vec<Slide>| {
        let last = out.last().expect("a slide is there");
        let base = last
            .title
            .strip_prefix(before)
            .and_then(|t| t.strip_suffix(after))
            .filter(|_| !after.is_empty() || !before.is_empty())
            .unwrap_or(&last.title)
            .to_string();
        out.push(Slide {
            title: more.replace("{title}", &base),
            parts: Vec::new(),
        });
    };
    let add = |out: &mut Vec<Slide>, text: String, kind: LineKind, level: usize| {
        let has = !out.last().expect("a slide is there").parts.is_empty();
        if has && used(out) + line_height(&text) > SLIDE_H {
            go_on(out);
        }
        let line = OnSlide::Line(SlideLine { text, kind, level });
        out.last_mut().expect("a slide is there").parts.push(line);
    };
    for p in placed(text) {
        // Two to four spaces a level, as models write lists.
        let level = (p.indent / 2).min(4);
        match p.block {
            Block::Heading(n, t) if n <= 2 => {
                if !titled && out.len() == 1 && out[0].parts.is_empty() {
                    out[0].title = plain(&t);
                } else {
                    out.push(Slide {
                        title: plain(&t),
                        parts: Vec::new(),
                    });
                }
                titled = true;
            }
            Block::Heading(_, t) => add(&mut out, t, LineKind::Heading, 0),
            // Line by line: a long transcript goes on over the slides.
            Block::Para(t) => para_lines(&t)
                .into_iter()
                .for_each(|l| add(&mut out, l, LineKind::Words, 0)),
            Block::Bullet(t) => add(&mut out, t, LineKind::Bullet, level),
            Block::Numbered(t) => {
                let (n, rest) = t.split_once(". ").unwrap_or(("1", &t));
                let n = n.parse().ok().filter(|n| *n > 0).unwrap_or(1);
                add(&mut out, rest.to_string(), LineKind::Number(n), level);
            }
            Block::Table(rows) => {
                let widths = slide_columns(&rows);
                let Some((head, rest)) = rows.split_first() else {
                    continue;
                };
                let head_h = row_height(head, &widths);
                let first = rest.first().map_or(0, |r| row_height(r, &widths));
                let mut room = SLIDE_H.saturating_sub(used(&out) + SLIDE_GAP);
                if room < head_h + first && used(&out) > 0 {
                    go_on(&mut out);
                    room = SLIDE_H - SLIDE_GAP;
                }
                let mut on = vec![head.clone()];
                let mut high = head_h;
                for row in rest {
                    let h = row_height(row, &widths);
                    if on.len() > 1 && high + h > room {
                        let full = std::mem::replace(&mut on, vec![head.clone()]);
                        let table = OnSlide::Table(full, p.aligns.clone());
                        out.last_mut().expect("a slide is there").parts.push(table);
                        go_on(&mut out);
                        room = SLIDE_H - SLIDE_GAP;
                        high = head_h;
                    }
                    high += h;
                    on.push(row.clone());
                }
                let table = OnSlide::Table(on, p.aligns);
                out.last_mut().expect("a slide is there").parts.push(table);
            }
            Block::Code(lines) => {
                for line in lines {
                    add(&mut out, line, LineKind::Code, 0);
                }
            }
            Block::Rule => {}
        }
    }
    out
}

const P_NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const P_TREE: &str =
    "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";

fn slide_shape(id: u32, name: &str, ph: &str, frame: &str, body: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr>{frame}</p:spPr><p:txBody><a:bodyPr><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>"
    )
}

fn slide_frame(x: u32, y: u32, w: u32, h: u32) -> String {
    format!("<a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>")
}

/// Runs of a slide's words, the `**bold**` ones bold, a `<br>` a line break; `more` goes in
/// each run's look.
fn slide_runs(text: &str, attrs: &str, more: &str) -> String {
    let mut out = String::new();
    for (words, bold) in runs(&broken_lines(text)) {
        let b = if bold && !attrs.contains(" b=") {
            " b=\"1\""
        } else {
            ""
        };
        for (i, line) in words.split('\n').enumerate() {
            if i > 0 {
                out.push_str("<a:br><a:rPr lang=\"ko-KR\"/></a:br>");
            }
            if !line.is_empty() {
                out.push_str(&format!(
                    "<a:r><a:rPr lang=\"ko-KR\"{attrs}{b}>{more}</a:rPr><a:t>{}</a:t></a:r>",
                    xml(line)
                ));
            }
        }
    }
    out
}

/// A slide's lines as paragraphs, its numbered lists counted by PowerPoint from the number
/// each starts at.
fn slide_lines(lines: &[&SlideLine]) -> String {
    // The numbered list open on each level: what it starts at, and its last number.
    let mut open: [Option<(u32, u32)>; 5] = [None; 5];
    lines
        .iter()
        .map(|l| {
            let level = l.level.min(4);
            let deep = if level > 0 {
                format!(" lvl=\"{level}\"")
            } else {
                String::new()
            };
            let none = "<a:pPr marL=\"0\" indent=\"0\"><a:buNone/></a:pPr>";
            let number = match l.kind {
                LineKind::Number(n) => Some(n),
                _ => None,
            };
            open[level] = number.map(|n| match open[level] {
                Some((start, last)) if n == last + 1 => (start, n),
                _ => (n, n),
            });
            open[level + 1..].fill(None);
            let (props, words) = match l.kind {
                LineKind::Bullet => (format!("<a:pPr{deep}/>"), slide_runs(&l.text, "", "")),
                LineKind::Number(n) => {
                    let start = open[level].map_or(n, |o| o.0).min(32_767);
                    let props = format!(
                        "<a:pPr{deep}><a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\" startAt=\"{start}\"/></a:pPr>"
                    );
                    (props, slide_runs(&l.text, "", ""))
                }
                LineKind::Words => (none.to_string(), slide_runs(&l.text, "", "")),
                LineKind::Heading => {
                    let color = "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>";
                    (none.to_string(), slide_runs(&l.text, " b=\"1\"", color))
                }
                LineKind::Code => {
                    let run = format!(
                        "<a:r><a:rPr lang=\"ko-KR\" sz=\"1600\"><a:latin typeface=\"Consolas\"/></a:rPr><a:t>{}</a:t></a:r>",
                        xml(&l.text)
                    );
                    (none.to_string(), run)
                }
            };
            format!("<a:p>{props}{words}</a:p>")
        })
        .collect()
}

/// A table on a slide: its header in the design's colours, stripes, each column where the
/// text puts it (else figures on the right).
fn slide_table(
    id: u32,
    y: u32,
    rows: &[Vec<String>],
    aligns: &[CellAlign],
    design: &Design,
) -> String {
    let widths = slide_columns(rows);
    let size = table_points(widths.len()) * 100;
    let paint = |rgb: [u8; 3]| {
        format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            hex(rgb)
        )
    };
    let lines: String = ["lnL", "lnR", "lnT", "lnB"]
        .iter()
        .map(|l| format!("<a:{l} w=\"9525\">{}</a:{l}>", paint(design.line)))
        .collect();
    let figures = |c: usize| {
        let mut cells = rows[1..]
            .iter()
            .filter_map(|r| r.get(c))
            .filter(|c| !c.trim().is_empty())
            .peekable();
        cells.peek().is_some() && cells.all(|c| crate::reportview::is_figure(c))
    };
    let sides: Vec<&str> = (0..widths.len())
        .map(|c| match aligns.get(c).copied().unwrap_or_default() {
            CellAlign::Center => " algn=\"ctr\"",
            CellAlign::Right => " algn=\"r\"",
            CellAlign::Auto if figures(c) => " algn=\"r\"",
            _ => "",
        })
        .collect();
    let mut high = 0;
    let body: String = rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let head = r == 0;
            let (fill, color, bold) = if head {
                (design.header, design.header_text, " b=\"1\"")
            } else if design.stripes && r % 2 == 0 {
                (design.stripe, design.text, "")
            } else {
                ([255, 255, 255], design.text, "")
            };
            let cells: String = sides
                .iter()
                .enumerate()
                .map(|(c, side)| {
                    let words = row.get(c).map_or("", String::as_str);
                    let attrs = format!(" sz=\"{size}\"{bold}");
                    let runs = slide_runs(words, &attrs, &paint(color));
                    let end = if runs.is_empty() {
                        format!("<a:endParaRPr lang=\"ko-KR\" sz=\"{size}\"/>")
                    } else {
                        String::new()
                    };
                    format!(
                        "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr{side}/>{runs}{end}</a:p></a:txBody><a:tcPr anchor=\"ctr\">{lines}{}</a:tcPr></a:tc>",
                        paint(fill)
                    )
                })
                .collect();
            let h = row_height(row, &widths);
            high += h;
            format!("<a:tr h=\"{h}\">{cells}</a:tr>")
        })
        .collect();
    let grid: String = widths
        .iter()
        .map(|w| format!("<a:gridCol w=\"{w}\"/>"))
        .collect();
    let frame = format!(
        "<p:xfrm><a:off x=\"{SLIDE_X}\" y=\"{y}\"/><a:ext cx=\"{}\" cy=\"{high}\"/></p:xfrm>",
        widths.iter().sum::<u32>()
    );
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{frame}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>{grid}</a:tblGrid>{body}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn slide_xml(slide: &Slide, design: &Design) -> String {
    let title = format!(
        "<a:p><a:r><a:rPr lang=\"ko-KR\"/><a:t>{}</a:t></a:r></a:p>",
        xml(&slide.title)
    );
    let mut shapes = slide_shape(2, "Title", "type=\"title\"", "", &title);
    let tables = slide.parts.iter().any(|p| matches!(p, OnSlide::Table(..)));
    let mut y = SLIDE_Y;
    let mut id = 3;
    let mut from = 0;
    // The text up to a table, the table, and so on down the slide.
    while from < slide.parts.len() || id == 3 {
        let lines: Vec<&SlideLine> = slide.parts[from..]
            .iter()
            .map_while(|p| match p {
                OnSlide::Line(l) => Some(l),
                OnSlide::Table(..) => None,
            })
            .collect();
        from += lines.len();
        if !lines.is_empty() || slide.parts.is_empty() {
            let mut body = slide_lines(&lines);
            if body.is_empty() {
                body.push_str("<a:p><a:endParaRPr lang=\"ko-KR\"/></a:p>");
            }
            let high: u32 = lines.iter().map(|l| line_height(&l.text)).sum();
            let frame = if tables {
                slide_frame(SLIDE_X, y, SLIDE_W, high)
            } else {
                String::new()
            };
            // The first text is the layout's own; a second one stands by itself.
            if id == 3 {
                shapes.push_str(&slide_shape(id, "Content", "idx=\"1\"", &frame, &body));
            } else {
                shapes.push_str(&text_box(id, &frame, &body));
            }
            y += high;
            id += 1;
        }
        if let Some(OnSlide::Table(rows, aligns)) = slide.parts.get(from) {
            shapes.push_str(&slide_table(id, y, rows, aligns, design));
            y += slide.parts[from].height();
            from += 1;
            id += 1;
        }
    }
    format!(
        "{XML_HEAD}<p:sld {P_NS}><p:cSld><p:spTree>{P_TREE}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

/// Text after a table, looking like the layout's own.
fn text_box(id: u32, frame: &str, body: &str) -> String {
    let levels: String = (0..5).map(slide_level).collect();
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Text {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{frame}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\"><a:normAutofit/></a:bodyPr><a:lstStyle>{levels}</a:lstStyle>{body}</p:txBody></p:sp>"
    )
}

/// How a slide's text looks at a list's depth: from the left, smaller, its mark.
fn slide_level(n: usize) -> String {
    let left = 285_750 + 342_900 * n;
    let size = [2200, 2000, 1800, 1600, 1600][n.min(4)];
    let mark = if n.is_multiple_of(2) { "•" } else { "–" };
    let l = n + 1;
    format!(
        "<a:lvl{l}pPr marL=\"{left}\" indent=\"-285750\" algn=\"l\"><a:spcBef><a:spcPts val=\"900\"/></a:spcBef><a:buFont typeface=\"Arial\"/><a:buChar char=\"{mark}\"/><a:defRPr sz=\"{size}\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/></a:defRPr></a:lvl{l}pPr>"
    )
}

/// The report design's colours and typeface as the file's theme.
fn theme_xml(design: &Design) -> String {
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>";
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    let font = |face: &str| {
        format!("<a:latin typeface=\"{face}\"/><a:ea typeface=\"{face}\"/><a:cs typeface=\"\"/>")
    };
    let color = |name: &str, hex: &str| format!("<a:{name}><a:srgbClr val=\"{hex}\"/></a:{name}>");
    format!(
        "{XML_HEAD}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Symphony\"><a:themeElements><a:clrScheme name=\"Symphony\">{}{}{}{}{}{}{}{}{}{}{}{}</a:clrScheme><a:fontScheme name=\"Symphony\"><a:majorFont>{}</a:majorFont><a:minorFont>{}</a:minorFont></a:fontScheme><a:fmtScheme name=\"Symphony\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        color("dk1", &hex(design.text)),
        color("lt1", "FFFFFF"),
        color("dk2", &hex(design.header)),
        color("lt2", &hex(design.tint)),
        color("accent1", &hex(design.mark)),
        color("accent2", "0D9488"),
        color("accent3", "D97706"),
        color("accent4", "DC2626"),
        color("accent5", "7C3AED"),
        color("accent6", "4B5563"),
        color("hlink", &hex(design.mark)),
        color("folHlink", "7C3AED"),
        font(design.typeface.word()),
        font(design.typeface.word()),
    )
}

fn pptx(lang: Lang, text: &str, title: &str, design: &Design) -> Result<Vec<u8>, String> {
    let slides = slides(lang, text, title);
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels_ns = "http://schemas.openxmlformats.org/package/2006/relationships";
    let empty = "<a:p><a:endParaRPr lang=\"ko-KR\"/></a:p>";
    // A rule under the title in the design's colour.
    let rule = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Rule\"/><p:cNvSpPr/><p:nvPr userDrawn=\"1\"/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>",
        slide_frame(SLIDE_X, 1_690_688, SLIDE_W, 28_575)
    );
    let levels: String = (0..5).map(slide_level).collect();
    let run_style = |size: u32, bold: &str, face: &str| {
        format!(
            "<a:defRPr sz=\"{size}\"{bold}><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"{face}-lt\"/><a:ea typeface=\"{face}-ea\"/></a:defRPr>"
        )
    };
    let master = format!(
        "{XML_HEAD}<p:sldMaster {P_NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{P_TREE}{}{}{rule}</p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn=\"l\">{}</a:lvl1pPr></p:titleStyle><p:bodyStyle>{levels}</p:bodyStyle><p:otherStyle><a:lvl1pPr>{}</a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>",
        // The title stands on its rule.
        slide_shape(
            2,
            "Title",
            "type=\"title\"",
            &slide_frame(SLIDE_X, 365_125, SLIDE_W, 1_325_563),
            empty
        )
        .replace("<a:bodyPr>", "<a:bodyPr anchor=\"b\">"),
        slide_shape(
            3,
            "Body",
            "type=\"body\" idx=\"1\"",
            &slide_frame(SLIDE_X, SLIDE_Y, SLIDE_W, SLIDE_H),
            empty
        ),
        run_style(3600, " b=\"1\"", "+mj"),
        run_style(1800, "", "+mn"),
    );
    let layout = format!(
        "{XML_HEAD}<p:sldLayout {P_NS} type=\"obj\" preserve=\"1\"><p:cSld name=\"Title and Content\"><p:spTree>{P_TREE}{}{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
        slide_shape(2, "Title", "type=\"title\"", "", empty),
        slide_shape(3, "Content", "idx=\"1\"", "", empty),
    );
    let mut types = String::new();
    let mut ids = String::new();
    let mut pres_rels = format!(
        "<Relationship Id=\"rId1\" Type=\"{rel}/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>"
    );
    let mut parts = Vec::new();
    for (i, slide) in slides.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!("<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"));
        ids.push_str(&format!(
            "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
            255 + n,
            n + 1
        ));
        pres_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"{rel}/slide\" Target=\"slides/slide{n}.xml\"/>",
            n + 1
        ));
        parts.push(part(
            &format!("ppt/slides/slide{n}.xml"),
            slide_xml(slide, design),
        ));
        parts.push(part(&format!("ppt/slides/_rels/slide{n}.xml.rels"), format!("{XML_HEAD}<Relationships xmlns=\"{rels_ns}\"><Relationship Id=\"rId1\" Type=\"{rel}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/></Relationships>")));
    }
    pres_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"{rel}/theme\" Target=\"theme/theme1.xml\"/>",
        slides.len() + 2
    ));
    parts.push(part("[Content_Types].xml", format!("{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{types}</Types>")));
    parts.push(part("_rels/.rels", format!("{XML_HEAD}<Relationships xmlns=\"{rels_ns}\"><Relationship Id=\"rId1\" Type=\"{rel}/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>")));
    parts.push(part("ppt/presentation.xml", format!("{XML_HEAD}<p:presentation {P_NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>")));
    parts.push(part(
        "ppt/_rels/presentation.xml.rels",
        format!("{XML_HEAD}<Relationships xmlns=\"{rels_ns}\">{pres_rels}</Relationships>"),
    ));
    parts.push(part("ppt/slideMasters/slideMaster1.xml", master));
    parts.push(part("ppt/slideMasters/_rels/slideMaster1.xml.rels", format!("{XML_HEAD}<Relationships xmlns=\"{rels_ns}\"><Relationship Id=\"rId1\" Type=\"{rel}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"{rel}/theme\" Target=\"../theme/theme1.xml\"/></Relationships>")));
    parts.push(part("ppt/slideLayouts/slideLayout1.xml", layout));
    parts.push(part("ppt/slideLayouts/_rels/slideLayout1.xml.rels", format!("{XML_HEAD}<Relationships xmlns=\"{rels_ns}\"><Relationship Id=\"rId1\" Type=\"{rel}/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>")));
    parts.push(part("ppt/theme/theme1.xml", theme_xml(design)));
    zipped(&parts)
}

// ── Hanword (HWPX) ──────────────────────────────────────────────

/// Paragraph shapes of a Hanword file: as the text runs, centred, to the right.
const HWP_SIDES: [&str; 3] = ["JUSTIFY", "CENTER", "RIGHT"];
/// The room between a page's margins, in Hanword's units (1/7200 inch).
const HWP_WIDTH: usize = 59528 - 2 * 8504;

/// One paragraph of a Hanword file. `inside` goes before its words (the page's setup, or a
/// table standing in it).
fn hwp_para(n: usize, side: usize, char_id: u8, words: &str, inside: &str) -> String {
    let lines: Vec<String> = words.split('\n').map(xml).collect();
    format!(
        "<hp:p id=\"{n}\" paraPrIDRef=\"{side}\" styleIDRef=\"0\" pageBreak=\"0\" columnBreak=\"0\" merged=\"0\">{inside}<hp:run charPrIDRef=\"{char_id}\"><hp:t>{}</hp:t></hp:run></hp:p>",
        lines.join("<hp:lineBreak/>")
    )
}

/// A table standing in a paragraph of its own (H1, OFFICE_FORMS 12-20): it was written as
/// lines of `a | b`.
fn hwp_table(n: usize, rows: &[Vec<String>], aligns: &[CellAlign], stripes: bool) -> String {
    let words: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| cell_words(c)).collect())
        .collect();
    let widths = crate::reportview::column_widths(&words, HWP_WIDTH as f32);
    let (cols, height) = (widths.len(), 1_400);
    let mut body = String::new();
    for (r, row) in words.iter().enumerate() {
        body.push_str("<hp:tr>");
        for (c, width) in widths.iter().enumerate() {
            let cell = row.get(c).map_or("", String::as_str);
            let side = match aligns.get(c).copied().unwrap_or_default() {
                CellAlign::Center => 1,
                CellAlign::Right => 2,
                CellAlign::Auto if r > 0 && crate::reportview::is_figure(cell) => 2,
                _ => 0,
            };
            // Border and fill 2 is a plain cell, 3 the header, 4 a stripe.
            let (fill, char_id) = match r {
                0 => (3, 2),
                r if stripes && r % 2 == 0 => (4, 0),
                _ => (2, 0),
            };
            body.push_str(&format!(
                "<hp:tc name=\"\" header=\"{}\" hasMargin=\"0\" protect=\"0\" editable=\"0\" dirty=\"0\" borderFillIDRef=\"{fill}\"><hp:subList id=\"\" textDirection=\"HORIZONTAL\" lineWrap=\"BREAK\" vertAlign=\"CENTER\" linkListIDRef=\"0\" linkListNextIDRef=\"0\" textWidth=\"0\" textHeight=\"0\" hasTextRef=\"0\" hasNumRef=\"0\">{}</hp:subList><hp:cellAddr colAddr=\"{c}\" rowAddr=\"{r}\"/><hp:cellSpan colSpan=\"1\" rowSpan=\"1\"/><hp:cellSz width=\"{}\" height=\"{height}\"/><hp:cellMargin left=\"510\" right=\"510\" top=\"141\" bottom=\"141\"/></hp:tc>",
                u8::from(r == 0),
                hwp_para(0, side, char_id, cell, ""),
                *width as usize,
            ));
        }
        body.push_str("</hp:tr>");
    }
    // Not "as a letter": such a table cannot run on to the next page.
    format!(
        "<hp:run charPrIDRef=\"0\"><hp:tbl id=\"{}\" zOrder=\"{n}\" numberingType=\"TABLE\" textWrap=\"TOP_AND_BOTTOM\" textFlow=\"BOTH_SIDES\" lock=\"0\" dropcapstyle=\"None\" pageBreak=\"CELL\" repeatHeader=\"1\" rowCnt=\"{}\" colCnt=\"{cols}\" cellSpacing=\"0\" borderFillIDRef=\"2\" noAdjust=\"0\"><hp:sz width=\"{HWP_WIDTH}\" widthRelTo=\"ABSOLUTE\" height=\"{}\" heightRelTo=\"ABSOLUTE\" protect=\"0\"/><hp:pos treatAsChar=\"0\" affectLSpacing=\"0\" flowWithText=\"1\" allowOverlap=\"0\" holdAnchorAndSO=\"0\" vertRelTo=\"PARA\" horzRelTo=\"COLUMN\" vertAlign=\"TOP\" horzAlign=\"LEFT\" vertOffset=\"0\" horzOffset=\"0\"/><hp:outMargin left=\"0\" right=\"0\" top=\"283\" bottom=\"283\"/><hp:inMargin left=\"510\" right=\"510\" top=\"141\" bottom=\"141\"/>{body}</hp:tbl></hp:run>",
        1_000 + n,
        rows.len(),
        height * rows.len(),
    )
}

/// Hancom's document format, a zip of XML (OWPML, KS X 6101).
///
/// 본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다. (Hancom asks for
/// this sentence in the program, its manual and its source.)
fn hwpx(text: &str, design: &Design) -> Result<Vec<u8>, String> {
    let hp = "xmlns:hp=\"http://www.hancom.co.kr/hwpml/2011/paragraph\"";
    let hs = "xmlns:hs=\"http://www.hancom.co.kr/hwpml/2011/section\"";
    let hh = "xmlns:hh=\"http://www.hancom.co.kr/hwpml/2011/head\" xmlns:hc=\"http://www.hancom.co.kr/hwpml/2011/core\"";
    // (character shape, words, the table standing in the paragraph)
    let mut lines: Vec<(u8, String, String)> = Vec::new();
    for p in placed(text) {
        let words = |id: u8, t: String| (id, t, String::new());
        match p.block {
            Block::Heading(_, t) => lines.push(words(1, plain(&t))),
            Block::Bullet(t) => lines.push(words(0, format!("• {}", plain(&t)))),
            Block::Numbered(t) | Block::Para(t) => lines.push(words(0, plain(&t))),
            Block::Table(rows) => {
                let table = hwp_table(lines.len(), &rows, &p.aligns, design.stripes);
                lines.push((0, String::new(), table));
            }
            Block::Code(code) => lines.extend(code.into_iter().map(|l| words(0, l))),
            Block::Rule => lines.push(words(0, String::new())),
        }
    }
    if lines.is_empty() {
        lines.push((0, String::new(), String::new()));
    }
    let section_head = "<hp:run charPrIDRef=\"0\"><hp:secPr textDirection=\"HORIZONTAL\" spaceColumns=\"1134\" tabStop=\"8000\" tabStopVal=\"4000\" tabStopUnit=\"HWPUNIT\" outlineShapeIDRef=\"0\" memoShapeIDRef=\"0\" textVerticalWidthHead=\"0\" masterPageCnt=\"0\"><hp:pagePr landscape=\"WIDELY\" width=\"59528\" height=\"84186\" gutterType=\"LEFT_ONLY\"><hp:margin header=\"4252\" footer=\"4252\" gutter=\"0\" left=\"8504\" right=\"8504\" top=\"5668\" bottom=\"4252\"/></hp:pagePr></hp:secPr></hp:run>";
    let body: String = lines
        .iter()
        .enumerate()
        .map(|(i, (id, t, table))| {
            let head = if i == 0 { section_head } else { "" };
            hwp_para(i, 0, *id, t, &format!("{head}{table}"))
        })
        .collect();
    let face = match design.typeface {
        crate::reportdesign::Typeface::Gothic => "맑은 고딕",
        crate::reportdesign::Typeface::Myeongjo => "바탕",
    };
    let faces: String = ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"]
        .iter()
        .map(|lang| format!("<hh:fontface lang=\"{lang}\" fontCnt=\"1\"><hh:font id=\"0\" face=\"{face}\" type=\"TTF\" isEmbedded=\"0\"/></hh:fontface>"))
        .collect();
    let char_pr = |id: u8, height: u32, color: &str, bold: &str| {
        format!(
            "<hh:charPr id=\"{id}\" height=\"{height}\" textColor=\"#{color}\" shadeColor=\"none\" useFontSpace=\"0\" useKerning=\"0\" symMark=\"NONE\" borderFillIDRef=\"1\"><hh:fontRef hangul=\"0\" latin=\"0\" hanja=\"0\" japanese=\"0\" other=\"0\" symbol=\"0\" user=\"0\"/><hh:ratio hangul=\"100\" latin=\"100\" hanja=\"100\" japanese=\"100\" other=\"100\" symbol=\"100\" user=\"100\"/><hh:spacing hangul=\"0\" latin=\"0\" hanja=\"0\" japanese=\"0\" other=\"0\" symbol=\"0\" user=\"0\"/><hh:relSz hangul=\"100\" latin=\"100\" hanja=\"100\" japanese=\"100\" other=\"100\" symbol=\"100\" user=\"100\"/><hh:offset hangul=\"0\" latin=\"0\" hanja=\"0\" japanese=\"0\" other=\"0\" symbol=\"0\" user=\"0\"/>{bold}</hh:charPr>"
        )
    };
    let border_fill = |id: u8, line: &str, color: [u8; 3], fill: Option<[u8; 3]>| {
        let sides: String = ["left", "right", "top", "bottom"]
            .iter()
            .map(|side| {
                format!(
                    "<hh:{side}Border type=\"{line}\" width=\"0.12 mm\" color=\"#{}\"/>",
                    hex(color)
                )
            })
            .collect();
        let brush = fill.map_or(String::new(), |rgb| {
            format!(
                "<hc:fillBrush><hc:winBrush faceColor=\"#{}\" hatchColor=\"#999999\" alpha=\"0\"/></hc:fillBrush>",
                hex(rgb)
            )
        });
        format!(
            "<hh:borderFill id=\"{id}\" threeD=\"0\" shadow=\"0\" centerLine=\"NONE\" breakCellSeparateLine=\"0\"><hh:slash type=\"NONE\" Crooked=\"0\" isCounter=\"0\"/><hh:backSlash type=\"NONE\" Crooked=\"0\" isCounter=\"0\"/>{sides}<hh:diagonal type=\"SOLID\" width=\"0.1 mm\" color=\"#000000\"/>{brush}</hh:borderFill>"
        )
    };
    let borders = [
        border_fill(1, "NONE", [0, 0, 0], None),
        border_fill(2, "SOLID", design.line, None),
        border_fill(3, "SOLID", design.line, Some(design.header)),
        border_fill(4, "SOLID", design.line, Some(design.stripe)),
    ]
    .concat();
    let paras: String = HWP_SIDES
        .iter()
        .enumerate()
        .map(|(i, side)| format!("<hh:paraPr id=\"{i}\" tabPrIDRef=\"0\" condense=\"0\" fontLineHeight=\"0\" snapToGrid=\"1\" suppressLineNumbers=\"0\" checked=\"0\"><hh:align horizontal=\"{side}\" vertical=\"BASELINE\"/><hh:heading type=\"NONE\" idRef=\"0\" level=\"0\"/><hh:breakSetting breakLatinWord=\"KEEP_WORD\" breakNonLatinWord=\"KEEP_WORD\" widowOrphan=\"0\" keepWithNext=\"0\" keepLines=\"0\" pageBreakBefore=\"0\" lineWrap=\"BREAK\"/><hh:autoSpacing eAsianEng=\"0\" eAsianNum=\"0\"/><hh:margin><hc:intent value=\"0\" unit=\"HWPUNIT\"/><hc:left value=\"0\" unit=\"HWPUNIT\"/><hc:right value=\"0\" unit=\"HWPUNIT\"/><hc:prev value=\"0\" unit=\"HWPUNIT\"/><hc:next value=\"0\" unit=\"HWPUNIT\"/></hh:margin><hh:lineSpacing type=\"PERCENT\" value=\"160\" unit=\"HWPUNIT\"/><hh:border borderFillIDRef=\"1\" offsetLeft=\"0\" offsetRight=\"0\" offsetTop=\"0\" offsetBottom=\"0\" connect=\"0\" ignoreMargin=\"0\"/></hh:paraPr>"))
        .collect();
    let header = format!(
        "{XML_HEAD}<hh:head {hh} version=\"1.4\" secCnt=\"1\"><hh:beginNum page=\"1\" footnote=\"1\" endnote=\"1\" pic=\"1\" tbl=\"1\" equation=\"1\"/><hh:refList><hh:fontfaces itemCnt=\"7\">{faces}</hh:fontfaces><hh:borderFills itemCnt=\"4\">{borders}</hh:borderFills><hh:charProperties itemCnt=\"3\">{}{}{}</hh:charProperties><hh:tabProperties itemCnt=\"1\"><hh:tabPr id=\"0\" autoTabLeft=\"0\" autoTabRight=\"0\"/></hh:tabProperties><hh:paraProperties itemCnt=\"3\">{paras}</hh:paraProperties><hh:styles itemCnt=\"1\"><hh:style id=\"0\" type=\"PARA\" name=\"바탕글\" engName=\"Normal\" paraPrIDRef=\"0\" charPrIDRef=\"0\" nextStyleIDRef=\"0\" langID=\"1042\" lockForm=\"0\"/></hh:styles></hh:refList></hh:head>",
        char_pr(0, 1000, "000000", ""),
        char_pr(1, 1600, &hex(design.mark), "<hh:bold/>"),
        char_pr(2, 1000, &hex(design.header_text), "<hh:bold/>"),
    );
    zipped(&[
        part("mimetype", "application/hwp+zip"),
        part(
            "version.xml",
            format!(
                "{XML_HEAD}<hv:HCFVersion xmlns:hv=\"http://www.hancom.co.kr/hwpml/2011/version\" tagetApplication=\"WORDPROCESSOR\" major=\"5\" minor=\"1\" micro=\"0\" buildNumber=\"0\" os=\"1\" xmlVersion=\"1.4\" application=\"Symphony Canvas\" appVersion=\"1.0\"/>"
            ),
        ),
        part(
            "META-INF/container.xml",
            format!(
                "{XML_HEAD}<ocf:container xmlns:ocf=\"urn:oasis:names:tc:opendocument:xmlns:container\" xmlns:hpf=\"http://www.hancom.co.kr/schema/2011/hpf\"><ocf:rootfiles><ocf:rootfile full-path=\"Contents/content.hpf\" media-type=\"application/hwpml-package+xml\"/></ocf:rootfiles></ocf:container>"
            ),
        ),
        part(
            "Contents/content.hpf",
            format!(
                "{XML_HEAD}<opf:package xmlns:opf=\"http://www.idpf.org/2007/opf/\" version=\"\" unique-identifier=\"\" id=\"\"><opf:metadata/><opf:manifest><opf:item id=\"header\" href=\"Contents/header.xml\" media-type=\"application/xml\"/><opf:item id=\"section0\" href=\"Contents/section0.xml\" media-type=\"application/xml\"/></opf:manifest><opf:spine><opf:itemref idref=\"header\" linear=\"yes\"/><opf:itemref idref=\"section0\" linear=\"yes\"/></opf:spine></opf:package>"
            ),
        ),
        part("Contents/header.xml", header),
        part(
            "Contents/section0.xml",
            format!("{XML_HEAD}<hs:sec {hs} {hp}>{body}</hs:sec>"),
        ),
    ])
}

// ── Web, RTF, PDF ───────────────────────────────────────────────

fn html_inline(text: &str) -> String {
    runs(text)
        .into_iter()
        .map(|(t, bold)| {
            if bold {
                format!("<strong>{}</strong>", xml(&t))
            } else {
                xml(&t)
            }
        })
        .collect()
}

/// A web page holding the text. Everything in it is escaped and the policy loads nothing.
fn html_page(text: &str, title: &str, design: &Design) -> String {
    let mut body = String::new();
    // The lists open now, one in another, by how far in their points are written.
    let mut lists: Vec<usize> = Vec::new();
    for p in placed(text) {
        if !matches!(p.block, Block::Bullet(_)) {
            body.push_str(&"</li>\n</ul>\n".repeat(lists.len()));
            lists.clear();
        }
        match p.block {
            Block::Heading(level, t) => {
                body.push_str(&format!("<h{level}>{}</h{level}>\n", html_inline(&t)));
            }
            Block::Bullet(t) => {
                while lists.len() > 1 && lists.last().is_some_and(|at| p.indent + 1 < *at) {
                    body.push_str("</li>\n</ul>\n");
                    lists.pop();
                }
                if lists.last().is_none_or(|at| p.indent > at + 1) {
                    body.push_str(if lists.is_empty() {
                        "<ul>\n"
                    } else {
                        "\n<ul>\n"
                    });
                    lists.push(p.indent);
                } else {
                    body.push_str("</li>\n");
                }
                body.push_str(&format!("<li>{}", html_inline(&t)));
            }
            Block::Numbered(t) if p.indent > 1 => body.push_str(&format!(
                "<p style=\"margin-left:{}em\">{}</p>\n",
                (p.indent / 2).min(8) * 2,
                html_inline(&t)
            )),
            Block::Numbered(t) | Block::Para(t) => body.push_str(&format!(
                "<p>{}</p>\n",
                html_inline(&t).replace('\n', "<br>\n")
            )),
            Block::Table(rows) => {
                body.push_str("<table>\n");
                for (r, row) in rows.iter().enumerate() {
                    let tag = if r == 0 { "th" } else { "td" };
                    let cells: String = row
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let side = match p.aligns.get(i).copied().unwrap_or_default() {
                                CellAlign::Center => " style=\"text-align:center\"",
                                CellAlign::Right => " style=\"text-align:right\"",
                                CellAlign::Auto if r > 0 && crate::reportview::is_figure(c) => {
                                    " style=\"text-align:right\""
                                }
                                _ => "",
                            };
                            let words = html_inline(&broken_lines(c)).replace('\n', "<br>");
                            format!("<{tag}{side}>{words}</{tag}>")
                        })
                        .collect();
                    body.push_str(&format!("<tr>{cells}</tr>\n"));
                }
                body.push_str("</table>\n");
            }
            Block::Code(lines) => {
                body.push_str(&format!("<pre>{}</pre>\n", xml(&lines.join("\n"))))
            }
            Block::Rule => body.push_str("<hr>\n"),
        }
    }
    body.push_str(&"</li>\n</ul>\n".repeat(lists.len()));
    format!(
        "<!doctype html>\n<html lang=\"ko\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>{}</title><style>body{{font-family:{font};font-size:{size}pt;line-height:1.6;max-width:820px;margin:32px auto;padding:0 16px;color:#{ink}}}h1,h2,h3,h4{{color:#{mark}}}table{{border-collapse:collapse;width:100%;margin:12px 0}}th,td{{border:1px solid #{line};padding:6px 10px;text-align:left}}th{{background:#{head};color:#{head_text}}}{stripes}thead{{display:table-header-group}}tr{{break-inside:avoid}}pre{{background:#f3f4f6;padding:12px;white-space:pre-wrap}}</style></head><body>\n{body}</body></html>\n",
        xml(title),
        font = design.typeface.css(),
        size = design.body_pt,
        ink = hex(design.text),
        mark = hex(design.mark),
        line = hex(design.line),
        head = hex(design.header),
        head_text = hex(design.header_text),
        stripes = if design.stripes {
            format!("tr:nth-child(odd) td{{background:#{}}}", hex(design.stripe))
        } else {
            String::new()
        },
    )
}

/// A page the model already wrote as HTML is kept; anything else is laid out as one.
fn html_file(text: &str, title: &str, design: &Design) -> String {
    let inner = unfenced(text);
    let start = inner.trim_start().to_ascii_lowercase();
    if start.starts_with("<!doctype html") || start.starts_with("<html") {
        inner
    } else {
        html_page(text, title, design)
    }
}

fn rtf_text(text: &str) -> String {
    let mut out = String::new();
    for unit in text.encode_utf16() {
        match unit {
            0x5C => out.push_str("\\\\"),
            0x7B => out.push_str("\\{"),
            0x7D => out.push_str("\\}"),
            0x20..=0x7E => out.push(unit as u8 as char),
            // RTF numbers are signed 16-bit; `?` is the fallback an old reader shows.
            _ => out.push_str(&format!("\\u{}?", unit as i16)),
        }
    }
    out
}

fn rtf(text: &str) -> String {
    let mut out = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Malgun Gothic;}}\\f0\\fs22\n");
    let mut line = |t: String, bold: bool| {
        let (open, close) = if bold {
            ("\\b\\fs30 ", "\\b0\\fs22")
        } else {
            ("", "")
        };
        out.push_str(&format!("{open}{}{close}\\par\n", rtf_text(&t)));
    };
    for block in blocks(text) {
        match block {
            Block::Heading(_, t) => line(plain(&t), true),
            Block::Bullet(t) => line(format!("• {}", plain(&t)), false),
            Block::Numbered(t) | Block::Para(t) => plain(&t)
                .split('\n')
                .for_each(|l| line(l.to_string(), false)),
            Block::Table(rows) => {
                for row in rows {
                    line(
                        row.iter().map(|c| plain(c)).collect::<Vec<_>>().join(" | "),
                        false,
                    );
                }
            }
            Block::Code(code) => code.into_iter().for_each(|l| line(l, false)),
            Block::Rule => line(String::new(), false),
        }
    }
    out.push('}');
    out
}

/// The installed browsers that print headless, best first.
fn browsers() -> Vec<std::path::PathBuf> {
    let bases: Vec<std::path::PathBuf> = if cfg!(windows) {
        ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(std::path::PathBuf::from)
            .collect()
    } else if cfg!(target_os = "linux") {
        ["/usr/bin", "/usr/local/bin", "/snap/bin", "/usr/lib64"]
            .iter()
            .map(std::path::PathBuf::from)
            .collect()
    } else {
        // The user's own Applications folder too.
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        std::iter::once(std::path::PathBuf::from("/Applications"))
            .chain(home.map(|h| h.join("Applications")))
            .collect()
    };
    browsers_in(&bases, |p| p.is_file())
}

/// The browsers that print headless found under `bases`: Edge first (every Windows
/// has it), then the others that print the same way (a PC without Edge had no PDF at all).
fn browsers_in(
    bases: &[std::path::PathBuf],
    exists: impl Fn(&std::path::Path) -> bool,
) -> Vec<std::path::PathBuf> {
    // Not `chromium-browser` in /usr/bin: on Ubuntu that is a script that offers to install
    // the snap. RHEL's Chromium (EPEL) has only that name there, so it is found where the
    // program itself is.
    #[cfg(target_os = "linux")]
    const BROWSERS: [&str; 6] = [
        "microsoft-edge",
        "google-chrome",
        "brave-browser",
        "brave",
        "chromium",
        "chromium-browser/chromium-browser",
    ];
    #[cfg(not(any(windows, target_os = "linux")))]
    const BROWSERS: [&str; 4] = [
        "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "Google Chrome.app/Contents/MacOS/Google Chrome",
        "Brave Browser.app/Contents/MacOS/Brave Browser",
        "Chromium.app/Contents/MacOS/Chromium",
    ];
    #[cfg(windows)]
    const BROWSERS: [&str; 4] = [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Chromium\Application\chrome.exe",
    ];
    BROWSERS
        .iter()
        .filter_map(|browser| {
            bases
                .iter()
                .map(|base| base.join(browser))
                .find(|p| exists(p))
        })
        .collect()
}

/// The folder a browser gets its page in and puts the PDF and its profile. A snap has a
/// `/tmp` of its own and sees nothing hidden in the home folder, so it printed nothing from
/// the usual place: it gets the folder that is its own.
fn print_base(browser: &Path, home: Option<&std::ffi::OsStr>) -> std::path::PathBuf {
    match (browser.strip_prefix("/snap/bin"), home) {
        (Ok(name), Some(home)) => Path::new(home).join("snap").join(name).join("common"),
        _ => std::env::temp_dir(),
    }
}

/// Prints the page with headless Edge, in its own throwaway profile. HTML the model wrote
/// is never passed in: the page is always the escaped one.
fn pdf(text: &str, title: &str, design: &Design) -> Result<Vec<u8>, String> {
    pdf_from_html(&pdf_page(text, title, design))
}

/// A page of the app's own making printed to PDF by headless Edge.
pub(crate) fn pdf_from_html(page: &str) -> Result<Vec<u8>, String> {
    first_pdf(&browsers(), |browser| pdf_by(browser, page))
}

/// The PDF of the first browser that makes one: an installed browser may not start at all
/// (Edge on an Ubuntu 24.04 whose AppArmor keeps its sandbox from working). One that took
/// the whole time limit ends it.
fn first_pdf(
    browsers: &[std::path::PathBuf],
    print: impl Fn(&Path) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let mut result = Err(NO_BROWSER.to_string());
    for browser in browsers {
        result = print(browser);
        if !matches!(&result, Err(e) if e == NO_FILE) {
            break;
        }
    }
    result
}

fn pdf_by(browser: &Path, page: &str) -> Result<Vec<u8>, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let base = print_base(browser, std::env::var_os("HOME").as_deref());
    let once = || {
        let dir = base.join(format!(
            "pc_pdf_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(|e| format!("PDF 만들기 실패: {e}"))?;
        let result = print_pdf(browser, &dir, page);
        // The browser's helpers, ended a moment ago, may still hold files of the profile.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        result
    };
    // A headless Edge on a busy machine now and then ends without the file: one more try,
    // in a fresh profile. A run that took the whole time limit is not tried again.
    match once() {
        Err(e) if e == NO_FILE => once(),
        other => other,
    }
}

const NO_FILE: &str = "PDF 만들기 실패: 브라우저가 파일을 만들지 못했습니다";
const NO_BROWSER: &str = "PDF를 만들려면 Microsoft Edge나 Chrome이 필요합니다. 웹 페이지(.html)로 저장한 뒤 브라우저에서 PDF로 인쇄하세요";

fn pdf_page(text: &str, title: &str, design: &Design) -> String {
    html_page(text, title, design)
}

/// The page file's address for the browser, its path encoded: written as it was, a `#`
/// or `%` in the temp folder (a user name with one) cut the address and Edge printed
/// nothing, every time.
fn page_address(source: &Path) -> Result<String, String> {
    reqwest::Url::from_file_path(source)
        .map(String::from)
        .map_err(|()| format!("PDF 만들기 실패: {}", source.display()))
}

fn print_pdf(edge: &Path, dir: &Path, page: &str) -> Result<Vec<u8>, String> {
    let source = dir.join("page.html");
    let output = dir.join("page.pdf");
    std::fs::write(&source, page).map_err(|e| format!("PDF 만들기 실패: {e}"))?;
    let address = page_address(&source)?;
    let mut command = std::process::Command::new(edge);
    command
        .arg("--headless")
        .arg("--disable-gpu")
        .arg("--disable-extensions")
        .arg("--no-first-run")
        .arg("--no-pdf-header-footer")
        .arg(format!("--user-data-dir={}", dir.join("profile").display()))
        .arg(format!("--print-to-pdf={}", output.display()))
        .arg(&address)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    let flags = crate::proctree::NO_WINDOW;
    #[cfg(not(windows))]
    let flags = 0;
    // Edge's helper processes go when the tree is dropped.
    let (mut child, _tree) = crate::proctree::spawn_in_tree(&mut command, flags)
        .map_err(|e| format!("PDF 만들기 실패: {e}"))?;
    let result = printed(&mut child, &output, std::time::Duration::from_secs(60));
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// The PDF, as soon as the file is whole. Edge stays on after it wrote it: for 1.5 to 16
/// seconds on a busy machine, and one of 66 had not ended a minute later (12-24). The
/// finished PDF was thrown away then.
fn printed(
    browser: &mut std::process::Child,
    output: &Path,
    limit: std::time::Duration,
) -> Result<Vec<u8>, String> {
    let started = std::time::Instant::now();
    let mut size = 0;
    loop {
        match browser.try_wait() {
            Ok(Some(_)) => break,
            Err(e) => return Err(format!("PDF 만들기 실패: {e}")),
            Ok(None) => {}
        }
        let now = std::fs::metadata(output).map_or(0, |m| m.len());
        if now > 0
            && now == size
            && let Ok(bytes) = std::fs::read(output)
            && bytes.starts_with(b"%PDF")
            && bytes.trim_ascii_end().ends_with(b"%%EOF")
        {
            return Ok(bytes);
        }
        if started.elapsed() > limit {
            return Err("PDF 만들기 시간이 초과됐습니다".to_string());
        }
        size = now;
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    match std::fs::read(output) {
        Ok(bytes) if bytes.starts_with(b"%PDF") => Ok(bytes),
        _ => Err(NO_FILE.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-01 G12: Edge prints when it is there; without it Chrome, Brave or Chromium
    /// do, wherever they are installed; with none there is no browser.
    #[cfg(windows)]
    #[test]
    fn a_pdf_needs_edge_or_another_browser_that_prints() {
        use std::path::{Path, PathBuf};
        let bases = [PathBuf::from(r"C:\PF86"), PathBuf::from(r"C:\Local")];
        fn with<'a>(have: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
            move |p| have.iter().any(|h| p == Path::new(h))
        }
        let edge = r"C:\PF86\Microsoft\Edge\Application\msedge.exe";
        let chrome = r"C:\PF86\Google\Chrome\Application\chrome.exe";
        let brave = r"C:\Local\BraveSoftware\Brave-Browser\Application\brave.exe";
        assert_eq!(
            browsers_in(&bases, with(&[chrome, edge])),
            [PathBuf::from(edge), PathBuf::from(chrome)],
            "Edge first"
        );
        assert_eq!(
            browsers_in(&bases, with(&[brave, chrome])),
            [PathBuf::from(chrome), PathBuf::from(brave)]
        );
        assert_eq!(
            browsers_in(&bases, with(&[brave])),
            [PathBuf::from(brave)],
            "in the user's own folder too"
        );
        assert!(browsers_in(&bases, with(&[])).is_empty());
    }

    /// Where each Linux puts a browser that prints: Arch's and Alpine's Chromium in
    /// /usr/bin, RHEL's (EPEL) only as /usr/bin/chromium-browser, which on Ubuntu is a
    /// script that offers the snap and is never used.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_pdf_finds_the_chromium_of_each_linux() {
        use std::path::{Path, PathBuf};
        let bases = ["/usr/bin", "/usr/local/bin", "/snap/bin", "/usr/lib64"].map(PathBuf::from);
        fn with<'a>(have: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
            move |p| have.iter().any(|h| p == Path::new(h))
        }
        let rhel = "/usr/lib64/chromium-browser/chromium-browser";
        assert_eq!(
            browsers_in(&bases, with(&["/usr/bin/chromium-browser", rhel])),
            [PathBuf::from(rhel)]
        );
        assert!(browsers_in(&bases, with(&["/usr/bin/chromium-browser"])).is_empty());
        assert_eq!(
            browsers_in(
                &bases,
                with(&["/usr/bin/chromium", "/usr/bin/google-chrome"])
            ),
            ["/usr/bin/google-chrome", "/usr/bin/chromium"].map(PathBuf::from)
        );
        assert_eq!(
            browsers_in(&bases, with(&["/snap/bin/chromium"])),
            [PathBuf::from("/snap/bin/chromium")]
        );
    }

    /// A browser that cannot start leaves the printing to the next one.
    #[test]
    fn the_next_browser_prints_when_one_makes_no_file() {
        let list = ["edge", "chrome", "brave"].map(std::path::PathBuf::from);
        let tried = std::cell::RefCell::new(Vec::new());
        let run = |answers: [Result<Vec<u8>, String>; 3]| {
            tried.borrow_mut().clear();
            first_pdf(&list, |b| {
                let mut tried = tried.borrow_mut();
                tried.push(b.display().to_string());
                answers[tried.len() - 1].clone()
            })
        };
        let none = || Err(NO_FILE.to_string());
        assert_eq!(run([none(), Ok(vec![1]), Ok(vec![2])]), Ok(vec![1]));
        assert_eq!(*tried.borrow(), ["edge", "chrome"]);
        assert_eq!(run([none(), none(), none()]), none());
        assert_eq!(tried.borrow().len(), 3);
        // Any other failure is the answer: the next browser would not do better.
        let late = || Err("late".to_string());
        assert_eq!(run([late(), Ok(vec![1]), Ok(vec![2])]), late());
        assert_eq!(tried.borrow().len(), 1);
        assert_eq!(first_pdf(&[], |_| Ok(vec![])), Err(NO_BROWSER.to_string()));
    }

    /// The Chromium of Ubuntu, a snap: sudo snap install chromium
    /// cargo test -- --ignored live_snap
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn live_snap_chromium_prints() {
        let pdf = pdf_by(
            Path::new("/snap/bin/chromium"),
            &pdf_page(DOC, "회의록", &look()),
        )
        .unwrap();
        assert!(pdf.len() > 1_000, "{}", pdf.len());
    }

    /// A snap cannot read the temp folder: its page goes into its own folder at home.
    #[test]
    fn a_snap_browser_prints_from_its_own_folder() {
        let home = std::ffi::OsStr::new("/home/a");
        assert_eq!(
            print_base(Path::new("/snap/bin/chromium"), Some(home)),
            Path::new("/home/a/snap/chromium/common")
        );
        for browser in ["/usr/bin/google-chrome", "/snap/other/chromium"] {
            assert_eq!(
                print_base(Path::new(browser), Some(home)),
                std::env::temp_dir()
            );
        }
        assert_eq!(
            print_base(Path::new("/snap/bin/chromium"), None),
            std::env::temp_dir()
        );
    }

    /// 2026-12-01 A5: a `#` or `%` in the folder is encoded in the page's address, so
    /// the browser opens the page instead of a cut-off name.
    #[test]
    fn the_page_address_encodes_its_folder() {
        let dir = std::env::temp_dir();
        for name in ["t#1", "p%41x", "사용자 이름"] {
            let page = dir.join(name).join("page.html");
            let address = page_address(&page).unwrap();
            let back = reqwest::Url::parse(&address)
                .unwrap()
                .to_file_path()
                .unwrap();
            assert_eq!(back, page, "{address}");
            assert!(!address.contains('#'), "{address}");
        }
    }
    use std::io::Read as _;

    const DOC: &str = "# 회의록\n\n**중요** 안건입니다 <태그> & 기호\n\n- 첫째\n- 둘째\n\n| 이름 | 금액 |\n|---|---|\n| 가 | 100 |\n| =1+1 | 007 |\n\n```\ncode()\n```\n";

    fn entry(bytes: &[u8], name: &str) -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut file = zip.by_name(name).unwrap_or_else(|_| panic!("no {name}"));
        let mut out = String::new();
        file.read_to_string(&mut out).unwrap();
        out
    }

    /// An AI answer that quotes one HTML block stays the report: the app lays the page out
    /// (with its safety policy), the quoted page is text in it.
    #[test]
    fn an_answer_quoting_html_is_saved_as_the_report() {
        let answer =
            "## 요약\n본문\n\n```html\n<html><script>alert(1)</script></html>\n```\n\n출처 [1]";
        let page = String::from_utf8(
            render_as_text(Lang::Ko, Path::new("r.html"), answer, "보고", &look()).unwrap(),
        )
        .unwrap();
        assert!(page.contains("Content-Security-Policy"), "{page}");
        assert!(page.contains("요약") && page.contains("출처"), "{page}");
        assert!(!page.contains("<script>"), "{page}");
        // The model's own file stays its own where asked for (a file node).
        let own = String::from_utf8(made("r.html", "```html\n<html><b>x</b></html>\n```")).unwrap();
        assert!(own.starts_with("<html>"), "{own}");
    }

    /// The design the app follows with none picked.
    fn look() -> Design {
        Design::plain()
    }

    fn made(name: &str, text: &str) -> Vec<u8> {
        render(Lang::Ko, Path::new(name), text, "제목", &look()).unwrap()
    }

    fn string(name: &str, text: &str) -> String {
        String::from_utf8(made(name, text)).unwrap()
    }

    #[test]
    fn markdown_is_read_into_blocks() {
        let parsed = blocks(DOC);
        assert_eq!(parsed[0], Block::Heading(1, "회의록".to_string()));
        assert!(matches!(&parsed[1], Block::Para(t) if t.starts_with("**중요**")));
        assert_eq!(parsed[2], Block::Bullet("첫째".to_string()));
        assert_eq!(
            parsed[4],
            Block::Table(vec![
                vec!["이름".to_string(), "금액".to_string()],
                vec!["가".to_string(), "100".to_string()],
                vec!["=1+1".to_string(), "007".to_string()],
            ])
        );
        assert_eq!(parsed[5], Block::Code(vec!["code()".to_string()]));
        assert_eq!(cells(r"| a\|b | c |"), vec!["a|b", "c"]);
        assert_eq!(heading("#없음"), None);
        assert_eq!(heading("####### 일곱"), None);
        assert!(matches!(blocks("3. 셋")[0], Block::Numbered(_)));
        assert!(matches!(blocks("2026. 11월")[0], Block::Para(_)));
        assert_eq!(blocks("---")[0], Block::Rule);
    }

    /// 2026-12-24, a real run: the names under "참석자" stood in one line of the Word file, and
    /// a transcript saved as a document was one paragraph.
    #[test]
    fn a_line_stays_a_line_in_every_document() {
        let turns = "화자 1: 지금부터 신제품 앱 출시 회의를 시작하겠습니다. 어디까지 됐습니까?\n화자 2: 네.\n화자 1: **2월 3일\n수요일**로 하겠습니다.";
        assert_eq!(blocks(turns), [Block::Para(turns.to_string())]);
        let docx = entry(&made("a.docx", turns), "word/document.xml");
        assert_eq!(docx.matches("<w:br/>").count(), 3, "{docx}");
        let hwpx = entry(&made("a.hwpx", turns), "Contents/section0.xml");
        assert_eq!(hwpx.matches("<hp:lineBreak/>").count(), 3, "{hwpx}");
        let page = string("a.html", turns);
        assert!(page.contains("됐습니까?<br>\n화자 2: 네.<br>\n"), "{page}");
        assert_eq!(string("a.rtf", turns).matches("\\par\n").count(), 4);
        let sheet = sheets(Lang::Ko, turns);
        assert_eq!(sheet[0].rows.len(), 4);
        assert_eq!(sheet[0].rows[3], ["수요일로 하겠습니다."]);
        let slide = entry(&made("a.pptx", turns), "ppt/slides/slide1.xml");
        for words in ["화자 2: 네.", "2월 3일", "수요일"] {
            assert!(
                slide.contains(&format!("<a:t>{words}</a:t>")),
                "{words}: {slide}"
            );
        }
        assert!(!slide.contains("**"), "{slide}");
        // An hour of talk does not run off the end of one slide.
        let long = slides(
            Lang::Ko,
            &"화자 1: 네, 그렇게 하겠습니다.\n".repeat(80),
            "회의",
        );
        assert!(long.len() > 3, "{}", long.len());
        assert!(
            long.iter()
                .all(|s| s.parts.iter().map(OnSlide::height).sum::<u32>() <= SLIDE_H)
        );
    }

    /// A text wrapped at a column is put together again, whatever its lines end with.
    #[test]
    fn a_wrapped_text_is_put_together_again() {
        let one = |text: &str| match blocks(text).remove(0) {
            Block::Para(t) => t,
            other => panic!("{other:?}"),
        };
        let mail = "Thank you for your order. We have received the payment and the beans\nwill be roasted on Monday morning. The parcel leaves the same day, and\nyou can follow it with the number below.";
        assert_eq!(one(mail), mail.replace('\n', " "));
        let korean = "지난주에 말씀드린 신제품 시음회 일정이 바뀌어 다시 알려 드립니다. 새\n날짜는 1월 12일이고 장소는 그대로 3층 회의실입니다.";
        assert_eq!(one(korean), korean.replace('\n', " "));
        // Lines that are lines: short ones, ones that end where a sentence does, and ones
        // where the next word would have fitted.
        for lines in [
            "받는 사람: 김민수\n보낸 사람: 박지영",
            "안녕하세요, 김민수 팀장님. 지난주에 부탁하신 견적서를 보내 드립니다.\n확인 부탁드립니다.",
            "The parcel leaves the same day, and you can follow it with the number\nBest regards,\nJane, on behalf of the whole roastery",
        ] {
            assert_eq!(one(lines), lines);
        }
        let fits = "a line that is well short of the widest one\nThe parcel leaves the same day, and you can follow it with the number\nbelow";
        assert_eq!(one(fits), fits);
    }

    #[test]
    fn inline_markdown_and_links_are_read() {
        assert_eq!(
            runs("앞 **굵게** 뒤"),
            vec![
                ("앞 ".to_string(), false),
                ("굵게".to_string(), true),
                (" 뒤".to_string(), false)
            ]
        );
        assert_eq!(plain("**짝이 안 맞음"), "**짝이 안 맞음");
        assert_eq!(plain("[글](http://a) `코드`"), "글 (http://a) 코드");
    }

    #[test]
    fn xml_escapes_and_drops_what_xml_cannot_hold() {
        assert_eq!(xml("<a&'\">\u{1}\t"), "&lt;a&amp;&apos;&quot;&gt;\t");
    }

    #[test]
    fn word_holds_headings_tables_and_escaped_text() {
        let body = entry(&made("a.docx", DOC), "word/document.xml");
        assert!(body.contains("w:val=\"Heading1\""));
        assert!(body.contains("<w:b/>"));
        assert!(body.contains("안건입니다 &lt;태그&gt; &amp; 기호"));
        assert!(body.contains("<w:tbl>"));
        assert!(
            body.contains("<w:numId w:val=\"1\"/>") && !body.contains("• 첫째"),
            "a real list, not a bullet typed in: {body}"
        );
        assert!(body.contains("code()"));
    }

    #[test]
    fn excel_types_cells_and_never_makes_formulas() {
        let sheet = entry(&made("a.xlsx", DOC), "xl/worksheets/sheet1.xml");
        assert!(sheet.contains("<c r=\"B2\"><v>100</v></c>"), "{sheet}");
        assert!(
            sheet.contains("<c r=\"A3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">=1+1</t>"),
            "{sheet}"
        );
        assert!(
            sheet.contains("<c r=\"B3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">007<"),
            "a code is not a number: {sheet}"
        );
        assert!(sheet.contains("s=\"1\""), "the header is bold");
        assert!(!sheet.contains("<f>"));
        let book = entry(&made("a.xlsx", DOC), "xl/workbook.xml");
        assert!(
            book.contains("name=\"회의록\"") && book.contains("name=\"본문\""),
            "{book}"
        );
    }

    #[test]
    fn excel_reads_json_csv_and_plain_lines() {
        let sheet = |text: &str| entry(&made("a.xlsx", text), "xl/worksheets/sheet1.xml");
        let from_json =
            sheet("```json\n[{\"이름\":\"가\",\"값\":1},{\"이름\":\"나\",\"값\":2}]\n```");
        assert!(
            from_json.contains(">이름<") && from_json.contains("<v>2</v>"),
            "{from_json}"
        );
        assert!(
            from_json.contains(
                "<c r=\"A1\" s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">이름<"
            ),
            "columns follow the text: {from_json}"
        );
        let arrays = sheet("[[\"a\",1],[\"b\",2]]");
        assert!(arrays.contains("<v>2</v>"), "{arrays}");
        let object = sheet("{\"합계\": 3}");
        assert!(
            object.contains(">합계<") && object.contains("<v>3</v>"),
            "{object}"
        );
        let csv = sheet("a,b\n\"1,5\",2");
        assert!(csv.contains(">1,5<") && csv.contains("<v>2</v>"), "{csv}");
        let tabs = sheet("a\tb\nc\td");
        assert!(tabs.contains("r=\"B2\""), "{tabs}");
        let lines = sheet("한 줄\n둘째 줄");
        assert!(
            lines.contains("한 줄 둘째 줄") || lines.contains(">한 줄<"),
            "{lines}"
        );
        assert!(!lines.contains("s=\"1\""), "words are not a header");
    }

    #[test]
    fn sheet_names_are_legal_and_unique() {
        let sheet = |name: &str| Sheet {
            name: name.to_string(),
            rows: vec![],
            header: false,
            ..Default::default()
        };
        let names = sheet_names(&[
            sheet("a/b*c"),
            sheet("AB C"),
            sheet("abc"),
            sheet("[]"),
            sheet(&"가".repeat(40)),
        ]);
        assert_eq!(names[0], "abc");
        assert_eq!(names[2], "abc 2");
        assert_eq!(names[3], "Sheet4");
        assert_eq!(names[4].chars().count(), 25);
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn slides_follow_headings_and_continue_when_full() {
        let parsed = slides(Lang::Ko, "# 표지\n## 다음\n", "제목");
        assert_eq!(parsed.len(), 2, "the second heading replaced the first");
        assert_eq!(parsed[0].title, "표지");
        let parsed = slides(
            Lang::Ko,
            "# 처음\n- 하나\n## 둘째\n본문\n### 작은 제목\n",
            "제목",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "처음");
        assert_eq!(parsed[1].title, "둘째");
        assert_eq!(parsed[1].parts.len(), 2);
        let long: String = (0..30).map(|i| format!("- 항목 {i}\n")).collect();
        let parsed = slides(Lang::Ko, &long, "제목");
        assert_eq!(parsed[0].title, "제목");
        assert!(parsed.len() >= 3);
        assert_eq!(parsed[1].title, "제목 (계속)");
        assert_eq!(parsed[2].title, "제목 (계속)", "not (계속) (계속)");
        assert!(parsed.iter().all(|s| s.parts.len() <= 9));
        let bytes = made("a.pptx", "# 표지\n\n## 다음 <쪽>\n- 내용");
        assert!(entry(&bytes, "ppt/slides/slide2.xml").contains("다음 &lt;쪽&gt;"));
        assert!(entry(&bytes, "ppt/presentation.xml").contains("r:id=\"rId3\""));
    }

    /// A table is a table on its slide, in the design's colours, and goes on with its
    /// header where it does not fit (it was lines of `a  |  b`); a list keeps its depth and
    /// counts itself, not twice; bold words stay bold.
    #[test]
    fn slides_hold_tables_and_real_lists() {
        let design = look();
        let doc = "# 보고\n\n**가장** 많이 팔림\n\n3. 셋\n4. 넷\n   - 속\n5. 다섯\n\n| 메뉴 | 수량 |\n|---|---|\n| 라떼<br>큰 | 1,200 |\n| <모카> | 800 |\n\n뒤 글\n";
        let bytes = made("a.pptx", doc);
        let slide = entry(&bytes, "ppt/slides/slide1.xml");
        assert_eq!(slide.matches("<a:tbl>").count(), 1, "{slide}");
        assert!(!slide.contains("  |  "), "{slide}");
        assert!(slide.contains(&format!("<a:srgbClr val=\"{}\"/>", hex(design.header))));
        assert!(slide.contains("<a:t>라떼</a:t></a:r><a:br>"), "{slide}");
        assert!(
            slide.contains(" b=\"1\"></a:rPr><a:t>가장</a:t>"),
            "{slide}"
        );
        assert_eq!(
            slide.matches("startAt=\"3\"").count(),
            3,
            "one list: {slide}"
        );
        assert!(
            slide.contains("<a:t>셋</a:t>") && !slide.contains("3. 셋"),
            "{slide}"
        );
        assert!(
            slide.contains("<a:pPr lvl=\"1\"/><a:r><a:rPr lang=\"ko-KR\"></a:rPr><a:t>속<"),
            "{slide}"
        );
        assert!(
            slide.contains(" algn=\"r\"/><a:r><a:rPr lang=\"ko-KR\" sz=\"1400\">"),
            "figures: {slide}"
        );
        assert!(slide.find("</a:tbl>").unwrap() < slide.find("뒤 글").unwrap());
        let theme = entry(&bytes, "ppt/theme/theme1.xml");
        assert!(theme.contains(&hex(design.mark)) && theme.contains(design.typeface.word()));
        // Forty rows: some a slide, the header on each, none lost.
        let long: String = (0..40).map(|i| format!("| 품목{i} | {i} |\n")).collect();
        let parsed = slides(
            Lang::Ko,
            &format!("## 표\n\n| 이름 | 수 |\n|---|---|\n{long}"),
            "t",
        );
        assert!(parsed.len() > 2, "{}", parsed.len());
        let mut rows = 0;
        for s in &parsed {
            let [OnSlide::Table(on, _)] = s.parts.as_slice() else {
                panic!("one table a slide");
            };
            assert_eq!(on[0], ["이름", "수"]);
            assert!(s.parts[0].height() <= SLIDE_H, "{}", s.parts[0].height());
            rows += on.len() - 1;
        }
        assert_eq!(rows, 40);
        // It reads back as it was written.
        let text = crate::attach::text_of("a.pptx", &bytes).unwrap();
        assert!(
            text.contains("| 메뉴 | 수량 |") && text.contains("뒤 글"),
            "{text}"
        );
    }

    /// I7: the names the app gives in a file follow the screen's language: a workbook's
    /// sheets ("데이터", "표 1", "본문") and a continued slide ("(계속)").
    #[test]
    fn generated_names_follow_the_screen_language() {
        let en = |name: &str, text: &str| {
            render(Lang::En, Path::new(name), text, "Title", &look()).unwrap()
        };
        let book = en(
            "a.xlsx",
            "intro\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nmore\n\n| c | d |\n|---|---|\n| 3 | 4 |\n",
        );
        let names = entry(&book, "xl/workbook.xml");
        for want in ["name=\"Table 1\"", "name=\"Table 2\"", "name=\"Text\""] {
            assert!(names.contains(want), "{want} not in {names}");
        }
        assert!(!names.contains("표") && !names.contains("본문"), "{names}");
        let data = entry(&en("d.xlsx", "x,y\n1,2\n"), "xl/workbook.xml");
        assert!(data.contains("name=\"Data\""), "{data}");
        let long: String = (0..30).map(|i| format!("- item {i}\n")).collect();
        let parsed = slides(Lang::En, &long, "Title");
        assert_eq!(parsed[1].title, "Title (continued)");
        assert_eq!(parsed[2].title, "Title (continued)", "not continued twice");
        let de = slides(Lang::De, &long, "Titel");
        let more = t(Lang::De, "{title} (계속)").replace("{title}", "Titel");
        assert_eq!(de[1].title, more);
        assert_eq!(de[2].title, more);
    }

    #[test]
    fn hanword_holds_the_text() {
        let bytes = made("a.hwpx", DOC);
        assert_eq!(entry(&bytes, "mimetype"), "application/hwp+zip");
        let section = entry(&bytes, "Contents/section0.xml");
        assert!(section.contains("<hp:t>회의록</hp:t>"));
        assert!(section.contains("&lt;태그&gt;"));
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let first = zip.by_index(0).unwrap();
        assert_eq!(first.name().unwrap(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }

    #[test]
    fn web_pages_escape_what_they_lay_out_and_keep_what_was_a_page() {
        let page = string("a.html", "# 제목\n<script>alert(1)</script>\n- 항목");
        assert!(!page.contains("<script>"), "{page}");
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("<ul>\n<li>항목</li>\n</ul>"), "{page}");
        assert!(page.contains("default-src 'none'"));
        let written = "```html\n<!DOCTYPE html><html><body>모델</body></html>\n```";
        assert_eq!(
            string("a.htm", written),
            "<!DOCTYPE html><html><body>모델</body></html>"
        );
    }

    #[test]
    fn rtf_escapes_and_writes_korean_as_unicode() {
        let out = string("a.rtf", "가{b}\\");
        assert!(
            out.contains(&format!("\\u{}?", '가' as u32 as u16 as i16)),
            "{out}"
        );
        assert!(out.contains("\\{b\\}\\\\"), "{out}");
        assert!(
            string("a.rtf", "x\\y").contains("x\\\\y"),
            "a lone backslash starts a command"
        );
        // Above U+7FFF a 16-bit unit is negative in RTF.
        assert_eq!(rtf_text("\u{D55C}"), format!("\\u{}?", 0xD55Cu16 as i16));
    }

    #[test]
    fn csv_quotes_guards_formulas_and_opens_in_excel() {
        let out = string(
            "a.csv",
            "| 이름 | 값 |\n|---|---|\n| a,b | =SUM(A1) |\n| \"q\" | -5 |\n| @x | +y |",
        );
        assert!(
            out.starts_with('\u{FEFF}'),
            "Excel reads Korean only with the mark"
        );
        assert!(out.contains("\"a,b\",'=SUM(A1)\r\n"), "{out}");
        assert!(out.contains("\"\"\"q\"\"\",-5\r\n"), "{out}");
        assert!(out.contains("'@x,'+y\r\n"), "{out}");
        let tabs = string("a.tsv", "| a | b |\n|---|---|\n| c | =d |");
        assert_eq!(tabs, "a\tb\r\nc\t'=d\r\n");
        assert_eq!(string("a.tsv", "표가 아닌 글"), "표가 아닌 글");
        assert_eq!(
            string("a.csv", "```\nx,y\n1,2\n```"),
            "\u{FEFF}x,y\r\n1,2\r\n"
        );
    }

    /// Repro 2026-12-12 R11: every CSV/TSV/XLSX the app writes, with a field that starts
    /// like a formula. A ragged `.csv` (no table to rebuild) was saved as written, its
    /// `=HYPERLINK` a live formula in Excel; the results table quoted it, which Excel runs
    /// as well.
    #[test]
    fn every_table_writer_guards_formulas() {
        let live = |text: &str, sep: char| -> Vec<String> {
            text.trim_start_matches('\u{FEFF}')
                .lines()
                .flat_map(|l| {
                    if sep == ',' {
                        csv_rows(l).into_iter().flatten().collect::<Vec<_>>()
                    } else {
                        l.split('\t').map(str::to_string).collect()
                    }
                })
                .filter(|c| c.starts_with(['=', '+', '@']) || c.starts_with("-x"))
                .collect()
        };
        let ragged = "a,b,c\n=HYPERLINK(\"http://x\"),2\n\"=1+1\",\"x, y\"\n-x\n-5,ok";
        let mut node =
            crate::node::PromptNode::new(1, "=t".to_string(), "p".to_string(), true, [0.0, 0.0]);
        node.output = "=1+1".to_string();
        let writers: Vec<(&str, String, char)> = vec![
            (
                "csv table",
                string("a.csv", "| a | b |\n|---|---|\n| =x | @y |"),
                ',',
            ),
            ("csv ragged", string("a.csv", ragged), ','),
            (
                "csv fenced ragged",
                string("a.csv", &format!("```\n{ragged}\n```")),
                ',',
            ),
            (
                "tsv table",
                string("a.tsv", "| a | b |\n|---|---|\n| =x | +y |"),
                '\t',
            ),
            ("tsv ragged", string("a.tsv", "a\tb\tc\n=1+1\t2"), '\t'),
            (
                "results csv",
                crate::share::results_table(std::slice::from_ref(&node), false, false),
                ',',
            ),
        ];
        for (name, text, sep) in &writers {
            assert!(live(text, *sep).is_empty(), "{name}: {text:?}");
        }
        // Numbers and plain words stay as written; quoting and line ends too.
        assert_eq!(
            guard_fields("-5,ok\r\n\"x, y\",\"=a\"", ','),
            "-5,ok\r\n\"x, y\",\"'=a\""
        );
        assert_eq!(guard_fields("표가 아닌 글", '\t'), "표가 아닌 글");
        // An xlsx writes text cells as inline strings: text to Excel, never a formula.
        let sheet = sheet_xml(
            &Sheet {
                name: "s".into(),
                rows: vec![vec!["=1+1".into()]],
                ..Default::default()
            },
            &mut Styles::default(),
            true,
        );
        assert!(sheet.contains("t=\"inlineStr\""), "{sheet}");
        assert!(!sheet.contains("<f>"), "{sheet}");
    }

    #[test]
    fn json_is_pretty_or_built_from_the_table() {
        assert_eq!(
            string("a.json", "```json\n{\"b\":1,\"a\":2}\n```"),
            "{\"b\":1,\"a\":2}",
            "valid JSON is left as written"
        );
        let ordered = string("a.json", "| z | a |\n|---|---|\n| 1 | 2 |");
        assert!(ordered.find("\"z\"") < ordered.find("\"a\""), "{ordered}");
        let table: serde_json::Value =
            serde_json::from_slice(&made("a.json", "| k | v |\n|---|---|\n| a | 1 |")).unwrap();
        assert_eq!(table, serde_json::json!([{"k":"a","v":"1"}]));
        let words: serde_json::Value = serde_json::from_slice(&made("a.json", "그냥 글")).unwrap();
        assert_eq!(words, serde_json::json!({"text":"그냥 글"}));
    }

    /// 12-31: a list in a list is one in the web page (and the PDF made of it) too.
    #[test]
    fn a_page_keeps_lists_inside_lists() {
        let design = look();
        let page = |text: &str| {
            let page = html_page(text, "t", &design);
            let at = page.find("<body>\n").unwrap() + 7;
            page[at..page.find("</body>").unwrap()].to_string()
        };
        assert_eq!(
            page("- 가\n  - 나\n  - 다\n    - 라\n- 마"),
            "<ul>\n<li>가\n<ul>\n<li>나</li>\n<li>다\n<ul>\n<li>라</li>\n</ul>\n</li>\n</ul>\n</li>\n<li>마</li>\n</ul>\n"
        );
        assert_eq!(
            page("- 가\n- 나\n\n끝"),
            "<ul>\n<li>가</li>\n<li>나</li>\n</ul>\n<p>끝</p>\n"
        );
        // A first point written further in than the ones after it.
        assert_eq!(
            page("    - 가\n- 나"),
            "<ul>\n<li>가</li>\n<li>나</li>\n</ul>\n"
        );
        assert_eq!(
            page("1. 가\n   2. 나"),
            "<p>1. 가</p>\n<p style=\"margin-left:2em\">2. 나</p>\n"
        );
        for text in [
            "- a\n    - b\n  - c\n - d\n        - e\n글\n- f",
            "- a\n\n  - b",
        ] {
            let page = page(text);
            for tag in ["ul", "li"] {
                let of = |s: String| page.matches(&s).count();
                assert_eq!(of(format!("<{tag}>")), of(format!("</{tag}>")), "{page}");
            }
        }
    }

    /// 12-31: "```npm install```" on one line is code in a text, and opens no block: its
    /// words were gone and all after it was code.
    #[test]
    fn code_on_one_line_opens_no_block() {
        assert!(opens_code("```") && opens_code("  ```rust") && opens_code("````md"));
        assert!(!opens_code("```npm install```") && !opens_code("``a``"));
        assert!(turns_code(true, "```") && !turns_code(false, "```a```"));
        let text = "먼저\n```npm install```\n## 다음\n글 ```*a*``` 끝\n```sh\nls\n```\n끝";
        let made = blocks(text);
        let page = format!("{made:?}");
        assert!(page.contains("npm install"), "{page}");
        assert!(page.contains("Heading"), "{page}");
        assert!(plain("글 ```*a*``` 끝").contains("*a*"));
        assert_eq!(crate::exec::split_items("```a```\n나"), ["```a```", "나"]);
    }

    #[test]
    fn plain_files_stay_as_written_and_code_loses_its_fence() {
        assert_eq!(string("a.txt", "```\n그대로\n```"), "```\n그대로\n```");
        assert_eq!(string("a.md", "# 그대로"), "# 그대로");
        assert_eq!(string("a", "그대로"), "그대로");
        assert_eq!(
            string("a.py", "설명 없이\n```python\nprint(1)\n```"),
            "print(1)"
        );
        assert_eq!(string("A.PY", "```\nx\n```"), "x");
        let two = "```\na\n```\n```\nb\n```";
        assert_eq!(string("a.py", two), two, "which one would it be?");
        assert_eq!(string("a.py", "```\n안 닫힘"), "```\n안 닫힘");
        let unclosed = "```\na\n```\n```\n안 닫힘";
        assert_eq!(string("a.py", unclosed), unclosed);
    }

    /// Edge runs what it opens, so a page the model wrote never reaches it unescaped.
    #[test]
    fn a_pdf_page_never_holds_html_the_model_wrote() {
        let page = pdf_page(
            "<!doctype html><html><script>alert(1)</script></html>",
            "제목",
            &look(),
        );
        assert!(!page.contains("<script>"), "{page}");
        assert!(page.contains("&lt;script&gt;"));
    }

    /// A browser that stays on after it wrote the file: the PDF is taken once it is whole,
    /// not before, and one that writes none ends at the limit.
    #[test]
    fn a_pdf_is_taken_from_a_browser_that_stays() {
        let dir = crate::store::TestDir::new("pdf-stays");
        let output = dir.path().join("page.pdf");
        let stays = || {
            let mut c = if cfg!(windows) {
                let mut c = std::process::Command::new("ping");
                c.args(["-n", "60", "127.0.0.1"]);
                c
            } else {
                let mut c = std::process::Command::new("sleep");
                c.arg("60");
                c
            };
            c.stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let secs = std::time::Duration::from_secs_f32;
        let mut browser = stays();
        std::fs::write(&output, "%PDF-1.4\nhalf of it").unwrap();
        let half = printed(&mut browser, &output, secs(0.4));
        assert_eq!(half.unwrap_err(), "PDF 만들기 시간이 초과됐습니다");
        let whole = "%PDF-1.4\nall of it\n%%EOF\n";
        std::fs::write(&output, whole).unwrap();
        let taken = printed(&mut browser, &output, secs(30.0));
        assert!(
            browser.try_wait().unwrap().is_none(),
            "it had ended by itself"
        );
        browser.kill().unwrap();
        browser.wait().unwrap();
        assert_eq!(taken.unwrap(), whole.as_bytes());
        // One that is gone: what it left counts as it is.
        std::fs::remove_file(&output).unwrap();
        assert_eq!(
            printed(&mut browser, &output, secs(5.0)).unwrap_err(),
            NO_FILE
        );
    }

    /// Runs the real Edge when this PC has one.
    #[test]
    fn pdf_is_printed_by_edge() {
        if browsers().is_empty() {
            return;
        }
        let bytes = made("a.pdf", DOC);
        assert!(bytes.starts_with(b"%PDF"));
        assert!(bytes.len() > 1000);
    }

    /// OFFICE_FORMS 12-20 E1: numbers as people write them go into Excel as values with
    /// their look; codes, card numbers and anything else stay words.
    #[test]
    fn excel_values_are_numbers_as_written() {
        assert_eq!(xlsx_value("1,234"), Some((1234.0, 2)));
        assert_eq!(xlsx_value("1,234.50"), Some((1234.5, 3)));
        assert_eq!(xlsx_value("7.5%"), Some((0.075, 5)));
        assert_eq!(xlsx_value("12%"), Some((0.12, 4)));
        assert_eq!(xlsx_value("4,000원"), Some((4000.0, 7)));
        assert_eq!(xlsx_value("₩3,000"), Some((3000.0, 9)));
        assert_eq!(xlsx_value("$1.50"), Some((1.5, 11)));
        assert_eq!(xlsx_value("-₩500"), Some((-500.0, 9)));
        assert_eq!(xlsx_value("42"), Some((42.0, 0)));
        assert_eq!(xlsx_value("2026-01-05"), Some((46027.0, 12)));
        assert_eq!(xlsx_value("2026.01.05"), Some((46027.0, 12)));
        for words in [
            "007",
            "1234567890123456",
            "=1+1",
            "1,23",
            "12abc",
            "",
            "2026-13-01",
            "₩",
        ] {
            assert_eq!(xlsx_value(words), None, "{words}");
        }
    }

    /// A `-` or `미정` among amounts leaves the others values (it made the whole column
    /// words, and the sum 0); a column mostly of words keeps its header on the left. More
    /// than a cell holds is cut where Excel counts it, or the file does not open.
    #[test]
    fn one_cell_of_words_leaves_the_others_values() {
        let doc = "| 품목 | 금액 | 비고 |\n|---|---|---|\n| 사과 | 4,000원 | 3 |\n| 배 | - | 품절 |\n| 감 | 미정 | 늦음 |\n| 귤 | 12,500원 | |\n";
        let sheet = entry(&made("a.xlsx", doc), "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains("<c r=\"B2\" s=\"7\"><v>4000</v></c>"),
            "{sheet}"
        );
        assert!(
            sheet.contains("<c r=\"B5\" s=\"7\"><v>12500</v></c>"),
            "{sheet}"
        );
        assert!(sheet.contains(">미정<") && sheet.contains(">-<"), "{sheet}");
        assert!(sheet.contains("<c r=\"C1\" s=\"1\""), "words: {sheet}");
        let emoji = "😀".repeat(20_000);
        let cut = in_a_cell(&emoji);
        assert_eq!(cut.encode_utf16().count(), CELL_UNITS);
        assert!(cut.ends_with("😀…"));
        assert_eq!(
            in_a_cell(&"가".repeat(CELL_UNITS)).chars().count(),
            CELL_UNITS
        );
        // Excel's calendar has a day that never was, 1900-02-29.
        assert_eq!(xlsx_value("1900-03-01"), Some((61.0, 12)));
        assert_eq!(xlsx_value("1900-02-28"), None);
        assert_eq!(number_in("1,200.5"), Some((1200.5, false)));
        assert_eq!(number_in("12.345%").map(|n| n.1), Some(true));
        assert_eq!(number_in("010"), None);
    }

    /// A column of written numbers sums in Excel. The styles the cells name are there.
    #[test]
    fn excel_writes_a_column_of_written_numbers_as_values() {
        let doc = "| 품목 | 금액 | 코드 |\n|---|---|---|\n| 사과 | 4,000원 | 007 |\n| 배 | 12,500원 | 12 |\n";
        let sheet = entry(&made("a.xlsx", doc), "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains("<c r=\"B2\" s=\"7\"><v>4000</v></c>"),
            "{sheet}"
        );
        assert!(
            sheet.contains("<c r=\"B3\" s=\"7\"><v>12500</v></c>"),
            "{sheet}"
        );
        assert!(sheet.contains(">007<"), "a code stays words: {sheet}");
        let styles = entry(&made("a.xlsx", doc), "xl/styles.xml");
        let count = format!("<cellXfs count=\"{}\">", BASE_STYLES + 1);
        assert!(styles.contains(&count), "{styles}");
        assert!(
            styles.contains("formatCode=\"#,##0&quot;원&quot;\""),
            "{styles}"
        );
        assert!(styles.contains("formatCode=\"yyyy-mm-dd\""), "{styles}");
    }

    /// 4.3-16: a canvas table as a workbook: joined cells joined, the header bold only
    /// when it is one, and read back as the app reads any workbook.
    #[test]
    fn a_canvas_table_saves_as_a_workbook_and_reads_back() {
        let mut table = crate::node::NoteTable::from_rows(vec![
            vec!["품목".into(), "수량".into(), "날짜".into()],
            vec!["사과".into(), "1,234".into(), "2026-01-05".into()],
            vec!["배".into(), "20".into(), "2026-02-01".into()],
        ]);
        assert!(table.merge([0, 0, 0, 1]));
        let bytes = xlsx_of_table(Lang::Ko, &table, &look()).unwrap();
        let sheet = entry(&bytes, "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains("<mergeCells count=\"1\"><mergeCell ref=\"A1:B1\"/></mergeCells>"),
            "{sheet}"
        );
        assert!(sheet.contains("s=\"1\""), "{sheet}");
        assert!(sheet.contains("<v>46027</v>"), "{sheet}");
        let text = crate::attach::text_of("t.xlsx", &bytes).unwrap();
        assert!(text.contains("2026-01-05"), "{text}");
        assert!(text.contains("1234") || text.contains("1,234"), "{text}");
        table.header = false;
        let sheet = entry(
            &xlsx_of_table(Lang::Ko, &table, &look()).unwrap(),
            "xl/worksheets/sheet1.xml",
        );
        assert!(!sheet.contains("s=\"1\""), "no header, no bold: {sheet}");
    }

    /// 4.3-16: a canvas table saved as a workbook and read back is the table as written:
    /// its numbers as they were typed (values in the file), its cells' line breaks, its
    /// codes and words. What Excel would show otherwise stays words.
    #[test]
    fn a_table_saved_to_excel_reads_back_as_written() {
        let rows: Vec<Vec<String>> = [
            ["품목", "수량", "단가", "비율", "금액", "메모", "번호"],
            [
                "사과",
                "1,200",
                "4,000원",
                "12.5%",
                "$3.50",
                "국산\n부사",
                "123456789012",
            ],
            ["배", "7", "2,500.50원", "3%", "$1", "", "007"],
            ["귤", "1.50", "₩3,000", "0.25%", "$2.25", "=1+1", "1.25"],
            [
                "감",
                "1,234,567",
                "500원",
                "100%",
                "$10",
                "2026-01-05",
                "-4",
            ],
        ]
        .iter()
        .map(|r| r.iter().map(|c| c.to_string()).collect())
        .collect();
        let table = crate::node::NoteTable::from_rows(rows.clone());
        let bytes = xlsx_of_table(Lang::Ko, &table, &look()).unwrap();
        let sheet = entry(&bytes, "xl/worksheets/sheet1.xml");
        // Numbers are values Excel adds up; the line break wraps.
        assert!(
            sheet.contains("<c r=\"B2\" s=\"2\"><v>1200</v></c>"),
            "{sheet}"
        );
        assert!(
            sheet.contains("<c r=\"G2\" s=\"14\"><v>123456789012</v></c>"),
            "{sheet}"
        );
        let wrapped = format!("<c r=\"F2\" s=\"{WRAP_STYLE}\" t=\"inlineStr\">");
        assert!(sheet.contains(&wrapped), "{sheet}");
        let dir = std::env::temp_dir().join(format!("symphony-xlsx-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.xlsx");
        std::fs::write(&path, &bytes).unwrap();
        let back = crate::tables::read_table_file(&path).map(|read| read.rows);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back.unwrap(), rows);
    }

    /// A number goes in with as many decimals as it is written with (as words it was left
    /// out of a total; 12-22, V1), and stays words where no format shows it as written.
    #[test]
    fn excel_shows_a_number_as_it_is_written() {
        for (cell, v, code) in [
            ("5.0", 5.0, "0.0"),
            ("1,200.5", 1200.5, "#,##0.0"),
            ("12.345%", 0.12345, "0.000%"),
            ("4,000.5원", 4000.5, "#,##0.0\"원\""),
            ("₩1,000.50", 1000.5, "\"₩\"#,##0.00"),
            ("$3.5", 3.5, "\"$\"#,##0.0"),
            ("1.2300", 1.23, "0.0000"),
            ("2,000.125", 2000.125, "#,##0.000"),
        ] {
            let (got, style) = xlsx_value(cell).unwrap_or_else(|| panic!("{cell} is words"));
            let of = NUMBER_STYLES.iter().find(|s| s.0 == style).map(|s| s.2);
            assert_eq!((got, of), (v, Some(code)), "{cell}");
        }
        for cell in ["1,200.12340", "12.34560%", "1.50000", "1,000.1230원"] {
            assert_eq!(xlsx_value(cell), None, "{cell}");
        }
        // As many decimals as each has, read back as written.
        for cell in [
            "1,333.33333",
            "12.3456%",
            "2,000.125원",
            "₩1,000.1255",
            "$3.125",
            "-1,200.12345",
        ] {
            let table = crate::node::NoteTable::from_rows(vec![vec![cell.to_string()]]);
            let bytes = xlsx_of_table(Lang::Ko, &table, &look()).unwrap();
            assert!(xlsx_value(cell).is_some(), "{cell} is words");
            let back = crate::attach::excel_table(&bytes).unwrap();
            assert_eq!(back.rows, [[cell]]);
        }
        assert_eq!(xlsx_value("1.50"), Some((1.5, 13)));
        assert_eq!(xlsx_value("123456789012"), Some((123456789012.0, 14)));
        assert_eq!(xlsx_value("12.375"), Some((12.375, 0)));
    }

    /// 4.3-17: the first Markdown table of an AI answer, as plain cells.
    #[test]
    fn the_first_table_of_an_answer_is_found() {
        let answer = "요약입니다.\n\n| **이름** | 메모 |\n|---|---|\n| [가](http://x) | 첫 줄<br>둘째 줄 |\n\n| 다른 | 표 |\n|---|---|\n| 1 | 2 |\n";
        let rows = first_table(answer).unwrap();
        assert_eq!(
            rows,
            vec![
                vec!["이름".to_string(), "메모".into()],
                vec!["가 (http://x)".into(), "첫 줄\n둘째 줄".into()],
            ]
        );
        assert_eq!(first_table("표가 없는 답"), None);
    }

    /// OFFICE_FORMS 12-20 E2: the header in the design's colours stays on screen and
    /// filters, a column goes where the Markdown puts it, and stripes follow the rows.
    #[test]
    fn excel_tables_have_a_header_a_filter_and_their_alignment() {
        let doc = "| 메뉴 | 가격 | 비고 |\n|:--|---:|:-:|\n| 라떼 | 4,500원 | 새 메뉴 |\n| 콜드브루 | 5,000원 | |\n\n본문 글이 있습니다.\n";
        let mut design = look();
        design.header = [0x12, 0x34, 0x56];
        design.header_text = [0xFE, 0xDC, 0xBA];
        let bytes = render(Lang::Ko, Path::new("a.xlsx"), doc, "제목", &design).unwrap();
        let sheet = entry(&bytes, "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains("<pane ySplit=\"1\" topLeftCell=\"A2\"")
                && sheet.contains("state=\"frozen\""),
            "{sheet}"
        );
        assert!(sheet.contains("<autoFilter ref=\"A1:C3\"/>"), "{sheet}");
        assert!(sheet.contains("sqref=\"A2:C3\""), "{sheet}");
        // The parts of a sheet come in the order Excel reads them in.
        let at = |part: &str| {
            sheet
                .find(part)
                .unwrap_or_else(|| panic!("no {part}: {sheet}"))
        };
        assert!(at("<sheetViews>") < at("<cols>") && at("<cols>") < at("<sheetData>"));
        assert!(
            at("</sheetData>") < at("<autoFilter")
                && at("<autoFilter") < at("<conditionalFormatting")
        );
        let styles = entry(&bytes, "xl/styles.xml");
        assert!(
            styles.contains("FF123456") && styles.contains("FFFEDCBA"),
            "{styles}"
        );
        // The style a cell names, as the file defines it.
        static XF: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"(?s)<xf [^>]*>.*?</xf>").unwrap());
        let xfs = styles.split("<cellXfs").nth(1).unwrap();
        let looks: Vec<&str> = XF.find_iter(xfs).map(|m| m.as_str()).collect();
        let look_of = |cell: &str| {
            let c = sheet.split(&format!("<c r=\"{cell}\"")).nth(1).unwrap();
            let n: usize = c
                .strip_prefix(" s=\"")
                .map_or(0, |c| c.split('"').next().unwrap().parse().unwrap());
            looks[n]
        };
        assert!(look_of("A2").contains("horizontal=\"left\""));
        assert!(
            look_of("B2").contains("horizontal=\"right\"")
                && look_of("B2").contains("numFmtId=\"165\"")
        );
        assert!(look_of("C2").contains("horizontal=\"center\""));
        assert!(
            look_of("B1").contains("horizontal=\"right\"")
                && look_of("B1").contains("fillId=\"2\"")
        );
        // Excel keeps the filter's range under a name of its own too.
        let book = entry(&bytes, "xl/workbook.xml");
        assert!(
            book.contains("$A$1:$C$3") && book.contains("_xlnm._FilterDatabase"),
            "{book}"
        );
        assert!(book.find("<bookViews>").unwrap() < book.find("<sheets>").unwrap());
        // No stripes where the design has none.
        design.stripes = false;
        let bytes = render(Lang::Ko, Path::new("a.xlsx"), doc, "제목", &design).unwrap();
        assert!(!entry(&bytes, "xl/worksheets/sheet1.xml").contains("conditionalFormatting"));
    }

    /// The words beside an answer's tables go to a sheet of their own, which the data
    /// nodes do not take for a table (it was read as one of a single column).
    #[test]
    fn the_sheet_of_words_is_no_table_to_the_data_nodes() {
        let doc = "# 검토\n\n머리글입니다.\n\n| 월 | 매출 |\n|---|---|\n| 1월 | 100 |\n| 2월 | 200 |\n\n맺음말입니다.\n";
        let text = crate::attach::text_of("a.xlsx", &made("a.xlsx", doc)).unwrap();
        assert!(
            text.contains("맺음말입니다."),
            "the words are still read: {text}"
        );
        let tables = crate::dataprof::tables_from_text(Lang::Ko, "a.xlsx", &text, false);
        assert_eq!(tables.len(), 1, "{tables:?}");
        assert_eq!(tables[0].header, ["월", "매출"]);
        assert_eq!(tables[0].rows.len(), 2, "{tables:?}");
        // Moved to the front in Excel, it is still no table.
        let (table, words) = text.split_once("[글 ").unwrap();
        let moved = format!("[글 {words}\n{table}");
        let tables = crate::dataprof::tables_from_text(Lang::Ko, "a.xlsx", &moved, false);
        assert_eq!(tables.len(), 1, "{tables:?}");
        assert_eq!(tables[0].rows.len(), 2);
        // A file of words only is read as before.
        let only = crate::attach::text_of("b.xlsx", &made("b.xlsx", "한 줄\n\n둘째 줄")).unwrap();
        assert!(only.starts_with("[시트 "), "{only}");
    }

    /// 12-25: one cell's own alignment goes to Excel, apart from its column's.
    #[test]
    fn a_cells_own_alignment_goes_to_excel() {
        let mut table = crate::node::NoteTable::from_rows(vec![
            vec!["a".into(), "b".into()],
            vec!["x".into(), "y".into()],
            vec!["z".into(), "w".into()],
        ]);
        table.set_side([1, 0, 1, 1], CellAlign::Center);
        assert!(table.merge([1, 0, 1, 1]));
        let bytes = xlsx_of_table(Lang::Ko, &table, &look()).unwrap();
        let styles = entry(&bytes, "xl/styles.xml");
        assert_eq!(styles.matches("horizontal=\"center\"").count(), 1);
        let sheet = entry(&bytes, "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains(&format!("<c r=\"A2\" s=\"{BASE_STYLES}\"")),
            "{sheet}"
        );
        assert!(sheet.contains("<c r=\"A3\" t="), "{sheet}");
    }

    /// A cell coloured on the canvas keeps its colour, and no stripe covers it.
    #[test]
    fn a_canvas_tables_colours_and_alignment_go_to_excel() {
        let mut table = crate::node::NoteTable::from_rows(vec![
            vec!["a".into(), "b".into()],
            vec!["1".into(), "".into()],
            vec!["x".into(), "y".into()],
        ]);
        table.fills = vec![crate::node::CellFill {
            r: 1,
            c: 1,
            rgb: [0xAB, 0xCD, 0xEF],
        }];
        table.aligns = vec![CellAlign::Center];
        let bytes = xlsx_of_table(Lang::Ko, &table, &look()).unwrap();
        assert!(entry(&bytes, "xl/styles.xml").contains("FFABCDEF"));
        let sheet = entry(&bytes, "xl/worksheets/sheet1.xml");
        assert!(
            sheet.contains("<c r=\"B2\" s=\""),
            "an empty cell has its colour: {sheet}"
        );
        assert!(!sheet.contains("conditionalFormatting"), "{sheet}");
    }

    /// W1: columns as wide as their words, the header repeated, figures on the right, and
    /// lists Word can renumber.
    #[test]
    fn word_documents_have_real_tables_and_lists() {
        let doc = "# 제목\n\n3. 셋\n4. 넷\n\n글\n\n1. 하나\n- 점\n  - 안쪽\n\n| 메뉴 이름이 긴 열 | 값 |\n|---|:-:|\n| 라떼<br>아이스 | 4,500 |\n\n| 수 |\n|---|\n| 1,234 |\n";
        let bytes = made("a.docx", doc);
        let body = entry(&bytes, "word/document.xml");
        assert_eq!(body.matches("<w:tblHeader/>").count(), 2, "{body}");
        assert!(
            body.contains("<w:jc w:val=\"center\"/>") && body.contains("<w:jc w:val=\"right\"/>")
        );
        assert!(
            body.contains("<w:br/>") && !body.contains("&lt;br&gt;"),
            "{body}"
        );
        static GRID: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r#"<w:gridCol w:w="(\d+)"/>"#).unwrap());
        let widths: Vec<u32> = GRID
            .captures_iter(&body)
            .map(|c| c[1].parse().unwrap())
            .collect();
        assert!(widths[0] > widths[1], "{widths:?}");
        let lists = entry(&bytes, "word/numbering.xml");
        assert!(
            lists.contains("<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"3\"/>"),
            "the list starts at 3: {lists}"
        );
        assert!(
            lists.contains("<w:num w:numId=\"3\">") && !lists.contains("<w:num w:numId=\"4\">")
        );
        assert!(
            body.contains("<w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/>"),
            "{body}"
        );
        // Every part the document names is there and typed, the page number among them.
        let types = entry(&bytes, "[Content_Types].xml");
        let rels = entry(&bytes, "word/_rels/document.xml.rels");
        for part in ["numbering", "footer1"] {
            assert!(types.contains(&format!("/word/{part}.xml")), "{types}");
            assert!(rels.contains(&format!("{part}.xml")), "{rels}");
        }
        assert!(entry(&bytes, "word/footer1.xml").contains(" PAGE "));
        assert!(body.contains("<w:footerReference w:type=\"default\" r:id=\"rId3\"/>"));
        // Read back, the document is the text it came from.
        let text = crate::attach::text_of("a.docx", &bytes).unwrap();
        for line in [
            "3. 셋",
            "4. 넷",
            "1. 하나",
            "- 점",
            "  - 안쪽",
            "| 라떼<br>아이스 | 4,500 |",
        ] {
            assert!(text.contains(line), "no {line:?} in {text}");
        }
    }

    /// The canvas's Word file takes the report design, as the AI window's does.
    #[test]
    fn a_word_file_takes_the_report_design() {
        let mut design = look();
        design.typeface = crate::reportdesign::Typeface::Myeongjo;
        design.header = [1, 2, 3];
        design.mark = [4, 5, 6];
        design.body_pt = 12.0;
        let doc = "# 제목\n\n| a |\n|---|\n| b |\n";
        let bytes = render(Lang::Ko, Path::new("a.docx"), doc, "", &design).unwrap();
        let styles = entry(&bytes, "word/styles.xml");
        assert!(
            styles.contains("Batang") && styles.contains("040506"),
            "{styles}"
        );
        assert!(styles.contains("<w:sz w:val=\"24\"/><w:lang"), "{styles}");
        assert!(entry(&bytes, "word/document.xml").contains("w:fill=\"010203\""));
        let page =
            String::from_utf8(render(Lang::Ko, Path::new("a.html"), doc, "", &design).unwrap())
                .unwrap();
        assert!(
            page.contains("#010203") && page.contains("#040506") && page.contains("12pt"),
            "{page}"
        );
    }

    /// H1: a table in a Hanword file is a table, not lines of `a | b`.
    #[test]
    fn hanword_tables_are_tables() {
        let doc =
            "글\n\n| 메뉴 | 가격 |\n|---|---|\n| 라떼 | 4,500 |\n| 콜드브루 | 5,000 |\n\n뒤 글";
        let bytes = made("a.hwpx", doc);
        let body = entry(&bytes, "Contents/section0.xml");
        assert!(body.contains("rowCnt=\"3\" colCnt=\"2\""), "{body}");
        assert!(!body.contains("메뉴 | 가격"), "{body}");
        assert_eq!(body.matches("<hp:tc ").count(), 6);
        // Every shape the paragraphs name is in the header.
        let head = entry(&bytes, "Contents/header.xml");
        for (named, kept) in [
            ("borderFillIDRef", "<hh:borderFill id"),
            ("paraPrIDRef", "<hh:paraPr id"),
            ("charPrIDRef", "<hh:charPr id"),
        ] {
            let ids: std::collections::BTreeSet<&str> = body
                .split(&format!("{named}=\""))
                .skip(1)
                .map(|r| r.split('"').next().unwrap())
                .collect();
            for id in ids {
                assert!(
                    head.contains(&format!("{kept}=\"{id}\"")),
                    "{named} {id}: {head}"
                );
            }
        }
        let text = crate::attach::text_of("a.hwpx", &bytes).unwrap();
        assert!(text.contains("| 라떼 | 4,500 |"), "{text}");
        assert!(text.find("글").unwrap() < text.find("| 메뉴").unwrap());
        assert!(
            text.find("| 메뉴").unwrap() < text.find("뒤 글").unwrap(),
            "{text}"
        );
    }

    /// Every file made is XML a reader accepts: each tag closed in turn.
    #[test]
    fn made_files_are_well_formed() {
        static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r#"<(/?)([A-Za-z_][\w:.-]*)((?:\s+[\w:.-]+="[^"<]*")*)\s*(/?)>"#)
                .unwrap()
        });
        let doc = "# 제목 <&>\"'\n\n글 **굵게** [링크](http://x)\n\n1. 하나\n   - 안\n2. 둘\n\n```\ncode <x>\n```\n\n---\n\n| a\\|b | `c` | **d** |\n|:-:|--:|---|\n| 1,000원 | 2026-01-05 | 다름 |\n| =1+1 | | <br>x |\n";
        for name in ["a.docx", "a.xlsx", "a.pptx", "a.hwpx"] {
            let bytes = made(name, doc);
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
            for i in 0..zip.len() {
                let mut file = zip.by_index(i).unwrap();
                let part = file.name().unwrap().to_string();
                if !part.ends_with(".xml") && !part.ends_with(".rels") {
                    continue;
                }
                let mut xml = String::new();
                file.read_to_string(&mut xml).unwrap();
                let body = xml.split_once("?>").unwrap().1;
                let mut open: Vec<String> = Vec::new();
                let mut at = 0;
                for tag in TAG.captures_iter(body) {
                    let whole = tag.get(0).unwrap();
                    assert!(
                        !body[at..whole.start()].contains(['<', '>']),
                        "{name} {part}: {}",
                        &body[at..whole.end()]
                    );
                    at = whole.end();
                    if &tag[1] == "/" {
                        assert_eq!(open.pop().as_deref(), Some(&tag[2]), "{name} {part}");
                    } else if &tag[4] != "/" {
                        open.push(tag[2].to_string());
                    }
                }
                assert!(open.is_empty(), "{name} {part}: {open:?} left open");
            }
        }
    }

    #[test]
    fn blocks_know_their_lines() {
        let text = "앞\n둘째 줄\n\n| a | b |\n|:-|-:|\n| 1 | 2 |\n글\n  - 안\n```\nx\n```";
        let found = placed(text);
        let lines: Vec<&str> = text.lines().collect();
        let first = |i: usize| lines[found[i].lines.start];
        assert_eq!(found[0].lines, 0..2);
        assert_eq!(found[1].lines, 3..6);
        assert_eq!(found[1].aligns, [CellAlign::Left, CellAlign::Right]);
        assert_eq!(first(2), "글");
        assert_eq!((found[3].indent, first(3)), (2, "  - 안"));
        assert_eq!(found[4].lines, 8..11);
        assert_eq!(placed("```\n열린 채").len(), 1, "a fence left open");
    }
}

#[cfg(test)]
mod repro1223 {
    use super::*;
    fn csv(text: &str) -> String {
        String::from_utf8(
            render(
                Lang::Ko,
                std::path::Path::new("a.csv"),
                text,
                "t",
                &crate::reportdesign::Design::plain(),
            )
            .unwrap(),
        )
        .unwrap()
    }
    #[test]
    fn r23_x3_two_tables_csv() {
        let s = csv(
            "| 품목 | 수량 |\n|---|---|\n| 가 | 1 |\n| 나 | 2 |\n\n글\n\n| 지역 | 매출 |\n|---|---|\n| 서울 | 10 |\n| 부산 | 20 |\n",
        );
        let t = crate::dataprof::tables_from_text(Lang::Ko, "a.csv", &s, false);
        assert_eq!(t.len(), 2, "{s:?}");
    }
    /// 2026-12-24, P3: a second table whose head row holds numbers is still its own table.
    #[test]
    fn r1224_p3_second_table_with_year_heads() {
        let count = |second: &str| {
            let s = csv(&format!(
                "| 품목 | 수량 |\n|---|---|\n| 가 | 1 |\n| 나 | 2 |\n\n글\n\n{second}"
            ));
            crate::dataprof::tables_from_text(Lang::Ko, "a.csv", &s, false).len()
        };
        let words = count("| 지역 | 매출 |\n|---|---|\n| 서울 | 10 |\n| 부산 | 20 |\n");
        let year = count("| 구분 | 2026 |\n|---|---|\n| 서울 | 10 |\n| 부산 | 20 |\n");
        let wider = count(
            "| 구분 | 2025 | 2026 |\n|---|---|---|\n| 서울 | 10 | 11 |\n| 부산 | 20 | 21 |\n",
        );
        assert_eq!(words, 2, "control");
        assert_eq!((year, wider), (2, 2), "tables found (year head, wider)");
    }
    /// 2026-12-24, P4: a gain written with its sign is a number, as the loss beside it is.
    #[test]
    fn r1224_p4_signed_gain_is_text() {
        assert!(xlsx_value("-15000000").is_some(), "control");
        assert!(
            xlsx_value("+15000000").is_some(),
            "the gain is text, the loss a number"
        );
        assert_eq!(safe_cell("+15000000"), "+15000000");
    }
    /// 2026-12-24, B3: rows of text with two tables, parted as the app writes them, are two
    /// sheets when they are saved again.
    #[test]
    fn r1224_b3_two_tables_in_rows_are_two_sheets() {
        for sep in [",", "\t"] {
            let text = "품목,수량\n가,1\n나,2\n\n\n지역,2024\n서울,10\n".replace(',', sep);
            let made = sheets(Lang::Ko, &text);
            let names: Vec<&str> = made.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, ["표 1", "표 2"], "{sep:?}");
            assert_eq!(
                made[0].rows,
                [["품목", "수량"], ["가", "1"], ["나", "2"]],
                "{sep:?}"
            );
            assert_eq!(made[1].rows, [["지역", "2024"], ["서울", "10"]], "{sep:?}");
        }
    }
    /// 2026-12-24, P7: both tables of an answer reach the .json file.
    #[test]
    fn r1224_p7_json_keeps_the_first_table_only() {
        let s = json(
            Lang::Ko,
            "| 품목 | 수량 |\n|---|---|\n| 가 | 1 |\n\n글\n\n| 지역 | 매출 |\n|---|---|\n| 서울 | 10 |\n",
        );
        assert!(s.contains("가") && s.contains("서울"), "{s}");
    }
    #[test]
    fn r23_x4_negative_currency() {
        assert_eq!(safe_cell("-4,000원"), "-4,000원");
    }
    #[test]
    fn r23_x6_grouped_long_fraction() {
        assert!(xlsx_value("1333.33333").is_some(), "setup");
        assert!(xlsx_value("1,333.33333").is_some());
    }
    #[test]
    fn r23_x7_phone_plus() {
        assert!(
            xlsx_value("+821012345678").is_none(),
            "{:?}",
            xlsx_value("+821012345678")
        );
    }
    #[test]
    fn r23_x8_big_json_int() {
        let s = csv("```json\n[{\"id\":12345678901234567890123}]\n```");
        assert!(s.contains("12345678901234567890123"), "{s}");
    }
    #[test]
    fn r23_x9_tsv_tab() {
        assert_eq!(
            crate::editwin::tables_in("이름\t비고\n가\t값").len(),
            1,
            "setup"
        );
        assert_eq!(crate::editwin::tables_in("이름\t비고\n가\t").len(), 1);
    }
    #[test]
    fn r23_n1_script_eats_text() {
        let t =
            crate::web::html_to_text("<p>앞</p><script>for(i=0;i<n;i++){x()}</script><p>본문</p>")
                .0;
        assert!(t.contains("본문"), "{t:?}");
    }
    #[test]
    fn r23_r11_empty_regex() {
        let row = crate::evals::Row::default();
        let c = [crate::evals::Check {
            kind: crate::evals::CheckKind::Regex,
            value: String::new(),
            ..Default::default()
        }];
        assert!(!crate::evals::grade("x", false, &row, &c).is_empty());
    }
}
