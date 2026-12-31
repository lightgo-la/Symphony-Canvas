//! Files attached to a node for the model to analyze.
//!
//! Text and office files are read here and sent as marked reference data, so every provider
//! can use them. Images go the vision way. PDFs go to the providers that read them natively:
//! the PDF parsers on crates.io can panic on a damaged file, and a release build aborts on panic.

use crate::i18n::t;
use crate::llm::{ContextBlock, DocumentInput, ImageInput, LlmRequest, MAX_IMAGES};
use crate::officeread::{unescape, xml_text};
use regex::Regex;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

/// Most files one node carries.
pub const MAX_ATTACHMENTS: usize = 10;
/// Most characters sent from one file, and from all of a node's files.
const MAX_FILE_CHARS: usize = 200_000;
const MAX_TOTAL_CHARS: usize = 400_000;
const MAX_TEXT_BYTES: u64 = 20 * 1024 * 1024;
pub(crate) const MAX_OFFICE_BYTES: u64 = 50 * 1024 * 1024;
/// A zip entry can unpack far past its file size.
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;
/// All the XML of one document together (slides, sections, sheets). Each part had its own
/// cap but not the sum: a small file of hundreds of packed 64 MB parts unpacked to many GB
/// and the app ran out of memory.
pub(crate) const MAX_TOTAL_XML_BYTES: usize = if cfg!(test) {
    1024 * 1024
} else {
    256 * 1024 * 1024
};

/// Most text one office document is read to. A sheet can name one shared string from any
/// number of cells and pad a row out to 1,024 columns: a 2 KB workbook of one 600 KB string
/// in 200 cells came to 117 MB of text before the 200,000-character cut applied.
const MAX_OFFICE_TEXT: usize = 4 * 1024 * 1024;
/// The same for a sheet that becomes a table on the canvas, which no model has to read:
/// 60,000 rows of six columns are past what a document is read to.
const MAX_TABLE_TEXT: usize = 48 * 1024 * 1024;

/// A budget for what a reader builds from input someone else made (an attached file, a
/// document in a knowledge folder). Such input can be small and still unpack or expand
/// without end, so every reader of it checks a size before reading (see `read_capped`) and
/// spends from a budget as it builds, stopping once the budget is gone.
pub(crate) struct Budget {
    left: usize,
}

impl Budget {
    pub(crate) fn new(limit: usize) -> Self {
        Self { left: limit }
    }

    /// Takes `n` bytes from the budget; false (and nothing taken) when they do not fit.
    pub(crate) fn take(&mut self, n: usize) -> bool {
        match self.left.checked_sub(n) {
            Some(left) => {
                self.left = left;
                true
            }
            None => false,
        }
    }

    /// `take`, as the error a document too large to read gives.
    fn spend(&mut self, n: usize) -> Result<(), String> {
        if self.take(n) {
            Ok(())
        } else {
            Err("문서의 내용이 너무 큽니다".to_string())
        }
    }
}

/// The file at `path`, read only when it is at most `limit` bytes: its size is asked first,
/// so a file of gigabytes is refused before any of it is in memory, and the read stops past
/// the limit for a file that grew in between.
pub(crate) fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let name = file_name(&path.to_string_lossy());
    checked_size(&path.to_string_lossy(), &name, limit)?;
    let file =
        std::fs::File::open(path).map_err(|e| format!("{name}: 파일을 읽지 못했습니다 ({e})"))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name}: 파일을 읽지 못했습니다 ({e})"))?;
    if bytes.len() as u64 > limit {
        return Err(format!(
            "{name}: 파일이 {}MB보다 큽니다",
            limit / 1024 / 1024
        ));
    }
    Ok(bytes)
}

/// The most bytes of a file read for its text, by its kind (PDFs are read elsewhere).
pub(crate) fn max_bytes(path: &str) -> u64 {
    match kind_of(path) {
        Kind::Office(_) => MAX_OFFICE_BYTES,
        _ => MAX_TEXT_BYTES,
    }
}
/// All of a node's PDFs together: base64 grows them by a third, and requests have size limits.
const MAX_PDF_BYTES: u64 = 15 * 1024 * 1024;

/// File types offered in the picker. Others can still be picked and are read as text.
pub const PICKER_EXTENSIONS: &[&str] = &[
    "txt", "md", "csv", "tsv", "json", "jsonl", "yaml", "yml", "xml", "html", "htm", "log", "ini",
    "toml", "sql", "py", "rs", "js", "ts", "java", "c", "cpp", "h", "cs", "go", "docx", "xlsx",
    "pptx", "hwpx", "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif",
];

/// Formats that hold no text this app can read, with what to do instead.
const REFUSED: &[(&str, &str)] = &[
    ("xls", "xlsx로 저장한 뒤 첨부하세요"),
    ("doc", "docx로 저장한 뒤 첨부하세요"),
    ("ppt", "pptx로 저장한 뒤 첨부하세요"),
    ("hwp", "hwpx로 저장한 뒤 첨부하세요"),
    ("bmp", "png나 jpg로 저장한 뒤 첨부하세요"),
    ("zip", "압축을 풀고 파일을 첨부하세요"),
    ("7z", "압축을 풀고 파일을 첨부하세요"),
    ("rar", "압축을 풀고 파일을 첨부하세요"),
    ("exe", "실행 파일은 첨부할 수 없습니다"),
    ("dll", "실행 파일은 첨부할 수 없습니다"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Office {
    Word,
    Excel,
    Slides,
    Hangul,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,
    Office(Office),
    Pdf,
    Image,
    /// A recording: read as text it was noise sent to the model.
    Audio,
}

/// What a model node says about a recording given to it.
const AUDIO_REFUSAL: &str = "음성 파일입니다 — 음성 → 텍스트 노드에 넣으세요";

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn kind_of(path: &str) -> Kind {
    match extension(path).as_str() {
        "docx" => Kind::Office(Office::Word),
        "xlsx" => Kind::Office(Office::Excel),
        "pptx" => Kind::Office(Office::Slides),
        "hwpx" => Kind::Office(Office::Hangul),
        "pdf" => Kind::Pdf,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" => Kind::Image,
        ext if crate::speech::AUDIO_EXTENSIONS.contains(&ext) => Kind::Audio,
        _ => Kind::Text,
    }
}

/// The file's name, for the list on the card and the label the model sees.
pub fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// Why a file can't be attached, when its type alone tells.
pub fn refusal(path: &str) -> Option<&'static str> {
    let ext = extension(path);
    REFUSED.iter().find(|(e, _)| *e == ext).map(|(_, why)| *why)
}

/// Why a question cannot take the file along, when its type alone tells.
pub(crate) fn unread(path: &str) -> Option<&'static str> {
    refusal(path).or((kind_of(path) == Kind::Audio).then_some(AUDIO_REFUSAL))
}

/// The file goes to an AI as a picture.
pub(crate) fn is_image(path: &str) -> bool {
    kind_of(path) == Kind::Image
}

/// A file sent only in part.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub name: String,
    pub total: usize,
    pub kept: usize,
}

#[derive(Debug, Default)]
struct Loaded {
    blocks: Vec<ContextBlock>,
    images: Vec<ImageInput>,
    documents: Vec<DocumentInput>,
    cuts: Vec<Cut>,
}

/// Reads the files into the request. Runs on the worker thread: a big file must not stall the
/// window. A file that can't be read stops the run, because an analysis that silently left
/// it out would look complete. Returns the files sent only in part.
pub fn add_to(req: &mut LlmRequest, paths: &[String]) -> Result<Vec<Cut>, String> {
    let loaded = load(paths)?;
    if req.images.len() + loaded.images.len() > MAX_IMAGES {
        return Err(format!(
            "이미지는 한 노드에 {MAX_IMAGES}장까지 보낼 수 있습니다"
        ));
    }
    req.context.extend(loaded.blocks);
    req.images.extend(loaded.images);
    req.documents.extend(loaded.documents);
    Ok(loaded.cuts)
}

fn load(paths: &[String]) -> Result<Loaded, String> {
    let mut out = Loaded::default();
    let mut budget = MAX_TOTAL_CHARS;
    let mut pdf_bytes = 0;
    for path in paths {
        let name = file_name(path);
        if let Some(why) = refusal(path) {
            return Err(format!("{name}: {why}"));
        }
        let text = match kind_of(path) {
            Kind::Audio => return Err(format!("{name}: {AUDIO_REFUSAL}")),
            Kind::Image => {
                out.images.push(ImageInput::from_file(Path::new(path))?);
                continue;
            }
            Kind::Pdf => {
                pdf_bytes += checked_size(path, &name, MAX_PDF_BYTES)?;
                if pdf_bytes > MAX_PDF_BYTES {
                    return Err(format!(
                        "{name}: 한 노드의 PDF는 합쳐서 {}MB까지입니다",
                        MAX_PDF_BYTES / 1024 / 1024
                    ));
                }
                out.documents.push(DocumentInput {
                    name,
                    media_type: "application/pdf".to_string(),
                    data: crate::llm::base64(&read(path)?),
                });
                continue;
            }
            Kind::Text => decode(&read_capped(Path::new(path), MAX_TEXT_BYTES)?)
                .map_err(|e| format!("{name}: {e}"))?,
            Kind::Office(format) => {
                office_text(&read_capped(Path::new(path), MAX_OFFICE_BYTES)?, format)
                    .map_err(|e| format!("{name}: {e}"))?
            }
        };
        if text.trim().is_empty() {
            return Err(format!("{name}: 읽을 수 있는 글자가 없습니다"));
        }
        let room = budget.min(MAX_FILE_CHARS);
        let total = text.chars().count();
        if total <= room {
            budget -= total;
            out.blocks
                .push(ContextBlock::new(format!("file:{name}"), text));
            continue;
        }
        let mut kept: String = text.chars().take(room).collect();
        budget -= room;
        if room > 0 {
            kept.push_str(&format!(
                "\n\n[첨부 파일이 잘렸습니다: 전체 {total}자 중 앞 {room}자만 포함]"
            ));
            out.blocks
                .push(ContextBlock::new(format!("file:{name}"), kept));
        }
        out.cuts.push(Cut {
            name,
            total,
            kept: room,
        });
    }
    Ok(out)
}

/// The text of a file already read, for the knowledge index: plain text and the office
/// formats. Images, PDFs and refused kinds have no text here.
pub fn text_of(path: &str, bytes: &[u8]) -> Result<String, String> {
    if let Some(why) = refusal(path) {
        return Err(why.to_string());
    }
    let text = match kind_of(path) {
        Kind::Image | Kind::Pdf | Kind::Audio => {
            return Err("글자로 읽지 않는 형식입니다".to_string());
        }
        Kind::Text if bytes.len() as u64 > MAX_TEXT_BYTES => {
            return Err("파일이 너무 큽니다".to_string());
        }
        Kind::Office(_) if bytes.len() as u64 > MAX_OFFICE_BYTES => {
            return Err("파일이 너무 큽니다".to_string());
        }
        Kind::Text => decode(bytes)?,
        Kind::Office(format) => office_text(bytes, format)?,
    };
    if text.trim().is_empty() {
        return Err("읽을 수 있는 글자가 없습니다".to_string());
    }
    Ok(text)
}

/// The words of a file of any kind that has some: a text (in the Korean encoding of Excel and
/// Notepad too), an office document or a PDF.
pub(crate) fn words_of(path: &Path) -> Result<String, String> {
    let name = path.to_string_lossy();
    match kind_of(&name) {
        Kind::Pdf => crate::pdftext::extract(path),
        Kind::Office(_) => text_of(&name, &read_capped(path, MAX_OFFICE_BYTES)?),
        Kind::Image | Kind::Audio => Err("글자로 읽지 않는 형식입니다".to_string()),
        Kind::Text => match refusal(&name) {
            Some(why) => Err(why.to_string()),
            None => decode(&read_capped(path, MAX_TEXT_BYTES)?),
        },
    }
}

/// The text of a PDF, for an AI that takes no such file. The last few are kept: a node that
/// is asked again, or calls tools, sends the same one each time.
pub(crate) fn pdf_words(doc: &DocumentInput) -> Result<ContextBlock, String> {
    use std::hash::{Hash as _, Hasher as _};
    static READ: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    doc.data.hash(&mut h);
    let of = h.finish();
    let kept = READ.lock().ok();
    let kept = kept.and_then(|r| r.iter().find(|(k, _)| *k == of).map(|(_, t)| t.clone()));
    let text = match kept {
        Some(text) => text,
        None => {
            let bytes = crate::mcpwire::decode_base64(&doc.data).ok_or("?")?;
            let text = crate::pdftext::extract_bytes(&bytes, std::time::Duration::from_secs(60))?;
            if let Ok(mut read) = READ.lock() {
                read.insert(0, (of, text.clone()));
                read.truncate(4);
            }
            text
        }
    };
    let total = text.chars().count();
    let mut words: String = text.chars().take(MAX_FILE_CHARS).collect();
    words.push_str("\n\n[PDF에서 글자만 뽑았습니다: 그림과 표의 모양은 들어 있지 않습니다]");
    if total > MAX_FILE_CHARS {
        words.push_str(&format!(
            "\n[첨부 파일이 잘렸습니다: 전체 {total}자 중 앞 {MAX_FILE_CHARS}자만 포함]"
        ));
    }
    Ok(ContextBlock::new(format!("file:{}", doc.name), words))
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: 파일을 읽지 못했습니다 ({e})", file_name(path)))
}

fn checked_size(path: &str, name: &str, limit: u64) -> Result<u64, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{name}: 파일을 찾지 못했습니다 ({e})"))?
        .len();
    if size > limit {
        return Err(format!(
            "{name}: 파일이 {}MB보다 큽니다",
            limit / 1024 / 1024
        ));
    }
    Ok(size)
}

/// Text in UTF-8 or UTF-16 (with a byte order mark), else the Korean legacy encoding Excel
/// and Notepad still save in. Evaluation datasets are read with it too.
pub(crate) fn decode(bytes: &[u8]) -> Result<String, String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Ok(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Ok(utf16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Ok(utf16(rest, u16::from_be_bytes));
    }
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("글자 파일이 아니라서 읽을 수 없습니다".to_string());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.to_string());
    }
    let (text, _, bad) = encoding_rs::EUC_KR.decode(bytes);
    if bad {
        return Err("글자 인코딩을 알 수 없습니다 (UTF-8로 저장해 보세요)".to_string());
    }
    Ok(text.into_owned())
}

fn utf16(bytes: &[u8], word: fn([u8; 2]) -> u16) -> String {
    let words: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| word(*c)).collect();
    String::from_utf16_lossy(&words)
}

type Zip<'a> = zip::ZipArchive<std::io::Cursor<&'a [u8]>>;

fn office_text(bytes: &[u8], format: Office) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "문서를 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
    match format {
        Office::Word => word_text(&mut zip, false),
        Office::Excel => excel_text(&mut zip),
        Office::Slides => numbered(&mut zip, "ppt/slides/slide", "슬라이드"),
        Office::Hangul => numbered(&mut zip, "Contents/section", "구역"),
    }
}

/// A Word document's text with its headings, lists, bold words and tables marked as
/// Markdown: a file the app saved, read back after it was changed in Word.
pub(crate) fn word_marked(bytes: &[u8]) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "문서를 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
    word_text(&mut zip, true)
}

/// A Word document's text, its lists marked and its tables as tables; with `full`, its
/// headings and bold words marked too.
fn word_text(zip: &mut Zip<'_>, full: bool) -> Result<String, String> {
    let mut unpacked = Budget::new(MAX_TOTAL_XML_BYTES);
    let document = entry(zip, "word/document.xml")?;
    unpacked.spend(document.len())?;
    // A document of plain paragraphs has neither.
    let styles = entry(zip, "word/styles.xml").unwrap_or_default();
    let numbering = entry(zip, "word/numbering.xml").unwrap_or_default();
    unpacked.spend(styles.len() + numbering.len())?;
    let marks = crate::officeread::WordMarks::read(&styles, &numbering, full);
    Ok(crate::officeread::marked_text(&document, &marks))
}

fn entry(zip: &mut Zip<'_>, name: &str) -> Result<String, String> {
    let file = zip
        .by_name(name)
        .map_err(|_| format!("문서 안에 {name}이(가) 없습니다"))?;
    let mut text = String::new();
    file.take(MAX_XML_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| "문서를 읽지 못했습니다".to_string())?;
    if text.len() as u64 > MAX_XML_BYTES {
        return Err("문서의 내용이 너무 큽니다".to_string());
    }
    Ok(text)
}

/// `prefix` + number + `.xml` entries in number order, each headed by `label` and its number.
fn numbered(zip: &mut Zip<'_>, prefix: &str, label: &str) -> Result<String, String> {
    let mut parts: Vec<(u32, String)> = zip
        .file_names()
        .filter_map(|name| {
            let name = name.ok()?;
            let n = name.strip_prefix(prefix)?.strip_suffix(".xml")?;
            Some((n.parse().ok()?, name.to_string()))
        })
        .collect();
    parts.sort();
    if parts.is_empty() {
        return Err("문서에서 내용을 찾지 못했습니다".to_string());
    }
    let mut out = String::new();
    let mut unpacked = Budget::new(MAX_TOTAL_XML_BYTES);
    for (n, name) in parts {
        let xml = entry(zip, &name)?;
        unpacked.spend(xml.len())?;
        out.push_str(&format!("[{label} {n}]\n"));
        out.push_str(&xml_text(&xml));
        out.push('\n');
    }
    Ok(out)
}

/// A workbook string's words, without how they are read (furigana), which stood after them.
fn string_text(xml: &str) -> String {
    xml_text(&crate::formsheet::PHONETIC.replace_all(xml, ""))
        .trim_end_matches('\n')
        .to_string()
}

/// The strings a workbook's cells point to. They count toward what the document unpacked
/// to, like its sheets.
fn shared_strings(zip: &mut Zip<'_>, unpacked: &mut Budget) -> Result<Vec<String>, String> {
    static SI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<si\b[^>]*?(?:/>|>(.*?)</si>)").unwrap());
    Ok(match entry(zip, "xl/sharedStrings.xml") {
        Ok(xml) => {
            unpacked.spend(xml.len())?;
            SI.captures_iter(&xml)
                .map(|c| c.get(1).map_or(String::new(), |m| string_text(m.as_str())))
                .collect()
        }
        // A workbook of numbers only has none.
        Err(_) => Vec::new(),
    })
}

/// A tab of a workbook.
struct Tab {
    name: String,
    /// The part it is in, when the workbook says.
    target: Option<String>,
    /// Hidden from the person who opens the workbook.
    hidden: bool,
}

/// The workbook's sheets, in tab order.
fn sheet_list(zip: &mut Zip<'_>, workbook: &str) -> Vec<Tab> {
    static SHEET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<sheet\b[^>]*>").unwrap());
    static HIDDEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\bstate="(?:hidden|veryHidden)""#).unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bname="([^"]*)""#).unwrap());
    static RID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\br:id="([^"]*)""#).unwrap());
    // Each sheet's file by its relationship id: chart sheets live elsewhere and tabs can
    // be reordered, so "the i-th tab is sheet{i}.xml" named the wrong sheets.
    let rels = entry(zip, "xl/_rels/workbook.xml.rels")
        .map(|x| workbook_rels(&x))
        .unwrap_or_default();
    SHEET
        .find_iter(workbook)
        .filter_map(|s| {
            let tag = s.as_str();
            let name = NAME.captures(tag).map(|n| unescape(&n[1]))?;
            let target = RID.captures(tag).and_then(|r| rels.get(&r[1]).cloned());
            Some(Tab {
                name,
                target,
                hidden: HIDDEN.is_match(tag),
            })
        })
        .collect()
}

/// A sheet's part: from its relationship, or, with none, numbered in creation order
/// (usually the tab order). `None` for what is not a worksheet (a chart sheet, a dialog
/// sheet): no cells to read.
fn sheet_part(i: usize, target: &Option<String>) -> Option<String> {
    match target {
        Some(t) if !t.contains("worksheets/") => None,
        Some(t) => Some(t.clone()),
        None => Some(format!("xl/worksheets/sheet{}.xml", i + 1)),
    }
}

/// A worksheet read for a canvas table.
pub(crate) struct SheetTable {
    pub(crate) rows: Vec<Vec<String>>,
    /// How many other sheets a person sees have something in them (not the one of an
    /// answer's words, `filegen::WORDS_SHEET`).
    pub(crate) others: usize,
    /// Its joined cells: rows and columns of `rows`, first and last.
    pub(crate) merges: Vec<[usize; 4]>,
    /// It was too large: only the rows at its beginning were read.
    pub(crate) cut: bool,
}

/// The first worksheet a person sees (a hidden one stood in for it), for a canvas table: a
/// cell's line breaks kept, and a number as its cell's format shows it (`1,200`, `4,000원`,
/// `12.5%`, a date), not the bare value the sheet holds (`1200`, `4000`, `0.125`). Rows empty
/// at the end are left out.
pub(crate) fn excel_table(bytes: &[u8]) -> Result<SheetTable, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "문서를 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
    let zip = &mut zip;
    let mut unpacked = Budget::new(MAX_TOTAL_XML_BYTES);
    let shared = shared_strings(zip, &mut unpacked)?;
    let workbook = entry(zip, "xl/workbook.xml")?;
    let sheets = sheet_list(zip, &workbook);
    let styles = entry(zip, "xl/styles.xml").ok();
    let dates = styles.as_deref().map(date_styles).unwrap_or_default();
    let shapes = styles.as_deref().map(number_shapes).unwrap_or_default();
    let base_1904 = workbook.contains("date1904=\"1\"") || workbook.contains("date1904=\"true\"");
    let mut parts: Vec<(bool, String)> = sheets
        .iter()
        .enumerate()
        .filter_map(|(i, tab)| Some((tab.hidden, sheet_part(i, &tab.target)?)))
        .collect();
    if parts.is_empty() {
        return Err("문서에서 시트를 찾지 못했습니다".to_string());
    }
    let first = parts.iter().position(|(hidden, _)| !hidden).unwrap_or(0);
    let (_, part) = parts.remove(first);
    let xml = entry(zip, &part)?;
    unpacked.spend(xml.len())?;
    let filled = |xml: &str| {
        (xml.contains("<v>") || xml.contains("<is>")) && !xml.contains(crate::filegen::WORDS_SHEET)
    };
    let mut others = 0;
    for (_, part) in parts.into_iter().filter(|(hidden, _)| !hidden) {
        if let Ok(xml) = entry(zip, &part) {
            // Too much to look into: the first sheet comes all the same.
            if unpacked.spend(xml.len()).is_err() {
                break;
            }
            others += usize::from(filled(&xml));
        }
    }
    let mut room = Budget::new(MAX_TABLE_TEXT);
    // With the empty rows in it, which part one table from the next: left out, two tables on
    // a sheet were added up as one (12-27, A11).
    let read = sheet_lines(&xml, &shared, &dates, Some(&shapes), base_1904, &mut room);
    let mut rows: Vec<Vec<String>> = read
        .rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|c| {
                    c.replace("\r\n", "\n")
                        .replace(['\r'], "\n")
                        .replace('\t', " ")
                })
                .collect()
        })
        .collect();
    while rows
        .last()
        .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
    {
        rows.pop();
    }
    let merges = (merged_cells(&xml).into_iter())
        .filter_map(|m| {
            let span = rows_of(&read.places, &m);
            let last = (span.end.min(rows.len())).checked_sub(1)?;
            // Its first row is where its words are.
            let there = read.places.get(span.start) == Some(&m.rows.0);
            (there && span.start <= last).then_some([span.start, m.cols.0, last, m.cols.1])
        })
        .filter(|[r0, c0, r1, c1]| r0 != r1 || c0 != c1)
        .collect();
    Ok(SheetTable {
        rows,
        others,
        merges,
        cut: !read.all,
    })
}

/// Cells a sheet has joined into one: rows as the sheet numbers them, columns from 0.
struct Merged {
    rows: (u64, u64),
    cols: (usize, usize),
}

fn merged_cells(xml: &str) -> Vec<Merged> {
    static MERGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<mergeCell\b[^>]*\bref="([A-Z]+)(\d+):([A-Z]+)(\d+)""#).unwrap()
    });
    MERGE
        .captures_iter(xml)
        .filter_map(|c| {
            let (from, to) = (c[2].parse().ok()?, c[4].parse().ok()?);
            Some(Merged {
                rows: (from, to),
                cols: (column_index(&c[1]), column_index(&c[3])),
            })
        })
        .collect()
}

/// Where the rows of `m` are among those read, whose numbers on the sheet are `places`.
fn rows_of(places: &[u64], m: &Merged) -> std::ops::Range<usize> {
    let from = places.partition_point(|p| *p < m.rows.0);
    from..places.partition_point(|p| *p <= m.rows.1).max(from)
}

/// A workbook read back (R2): each sheet's name, whether it is the sheet of an answer's
/// words (`filegen::WORDS_SHEET`), and its cells as their formats show them (`4,500`,
/// `12%`, a date), not the bare values the sheet holds. Rows empty at the end are left out.
#[allow(clippy::type_complexity)]
pub(crate) fn excel_sheets(bytes: &[u8]) -> Result<Vec<(String, bool, Vec<Vec<String>>)>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "문서를 열지 못했습니다 (암호가 걸렸거나 손상된 파일)".to_string())?;
    let zip = &mut zip;
    let mut unpacked = Budget::new(MAX_TOTAL_XML_BYTES);
    let shared = shared_strings(zip, &mut unpacked)?;
    let workbook = entry(zip, "xl/workbook.xml")?;
    let sheets = sheet_list(zip, &workbook);
    let styles = entry(zip, "xl/styles.xml").ok();
    let dates = styles.as_deref().map(date_styles).unwrap_or_default();
    let shapes = styles.as_deref().map(number_shapes).unwrap_or_default();
    let base_1904 = workbook.contains("date1904=\"1\"") || workbook.contains("date1904=\"true\"");
    let mut room = Budget::new(MAX_OFFICE_TEXT);
    let mut out = Vec::new();
    for (i, Tab { name, target, .. }) in sheets.iter().enumerate() {
        let Some(path) = sheet_part(i, target) else {
            continue;
        };
        let Ok(xml) = entry(zip, &path) else {
            continue;
        };
        unpacked.spend(xml.len())?;
        let words = xml.contains(crate::filegen::WORDS_SHEET);
        let (rows, all) = sheet_cells(&xml, &shared, &dates, Some(&shapes), base_1904, &mut room);
        if !all {
            return Err("파일이 너무 큽니다".to_string());
        }
        let mut rows: Vec<Vec<String>> = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|c| c.replace("\r\n", "\n").replace('\r', "\n"))
                    .collect()
            })
            .collect();
        while rows
            .last()
            .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
        {
            rows.pop();
        }
        out.push((name.clone(), words, rows));
    }
    if out.is_empty() {
        return Err("문서에서 시트를 찾지 못했습니다".to_string());
    }
    Ok(out)
}

/// Every sheet as tab-separated rows under its name.
fn excel_text(zip: &mut Zip<'_>) -> Result<String, String> {
    let mut unpacked = Budget::new(MAX_TOTAL_XML_BYTES);
    let shared = shared_strings(zip, &mut unpacked)?;
    let workbook = entry(zip, "xl/workbook.xml")?;
    let sheets = sheet_list(zip, &workbook);
    let styles = entry(zip, "xl/styles.xml").ok();
    let dates = styles.as_deref().map(date_styles).unwrap_or_default();
    // Bare values but for codes: `00000` shows a postcode's zeros, which are part of it.
    let codes: Vec<Option<NumShape>> = (styles.as_deref().map(number_shapes))
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.filter(|s| s.whole > 1 && s.decimals == 0 && !s.grouped && !s.percent))
        .collect();
    let base_1904 = workbook.contains("date1904=\"1\"") || workbook.contains("date1904=\"true\"");
    let mut out = String::new();
    // What the sheets expand to: every cell that names a shared string copies it.
    let mut room = Budget::new(MAX_OFFICE_TEXT);
    for (i, tab) in sheets.iter().enumerate() {
        let (name, target) = (&tab.name, &tab.target);
        let Some(path) = sheet_part(i, target) else {
            continue;
        };
        let Ok(xml) = entry(zip, &path) else {
            continue;
        };
        unpacked.spend(xml.len())?;
        // Words the app put on a sheet of their own are no table (`filegen::WORDS_SHEET`).
        let words = xml.contains(crate::filegen::WORDS_SHEET);
        let head = if words {
            format!("[글 {name}]\n")
        } else if tab.hidden {
            format!("[시트 {name} (숨긴 시트)]\n")
        } else {
            format!("[시트 {name}]\n")
        };
        let mut fitted = room.take(head.len() + 1);
        if fitted {
            out.push_str(&head);
            let (rows, all) = sheet_rows(&xml, &shared, &dates, &codes, base_1904, &mut room);
            out.push_str(&rows);
            out.push('\n');
            fitted = all;
        }
        if !fitted {
            // Cut, and said so in the text: the model, or a search of the knowledge base,
            // must not take the first part for the whole workbook.
            out.push_str(&cut_notice());
            out.push('\n');
            break;
        }
    }
    if out.is_empty() {
        return Err("문서에서 시트를 찾지 못했습니다".to_string());
    }
    Ok(out)
}

/// The line that ends a workbook's text read only in part (in Korean: the model reads it,
/// and the data analysis finds it by it).
pub(crate) fn cut_notice() -> String {
    cut_notice_in(crate::i18n::Lang::Ko)
}

/// The same notice in the screen's language, for the data analysis report.
pub(crate) fn cut_notice_in(lang: crate::i18n::Lang) -> String {
    cut_at(lang, MAX_OFFICE_TEXT)
}

/// The same for a sheet too large to become a canvas table whole.
pub(crate) fn table_cut_notice(lang: crate::i18n::Lang) -> String {
    cut_at(lang, MAX_TABLE_TEXT)
}

fn cut_at(lang: crate::i18n::Lang, bytes: usize) -> String {
    t(lang, "[문서가 너무 커서 앞 {n}MB만 읽었습니다]")
        .replace("{n}", &(bytes / 1024 / 1024).to_string())
}

/// Whether `line` is the line a workbook read only in part ends with (`cut_notice`): no row
/// of the sheet, and what the data analysis must say its figures are short of.
pub(crate) fn is_cut_notice(line: &str) -> bool {
    line.trim_end() == cut_notice()
}

/// `rId` → part path under the zip root, from `xl/_rels/workbook.xml.rels`.
fn workbook_rels(xml: &str) -> std::collections::HashMap<String, String> {
    static REL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<Relationship\b[^>]*>").unwrap());
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bId="([^"]*)""#).unwrap());
    static TARGET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bTarget="([^"]*)""#).unwrap());
    REL.find_iter(xml)
        .filter_map(|m| {
            let tag = m.as_str();
            let id = ID.captures(tag)?[1].to_string();
            let target = unescape(&TARGET.captures(tag)?[1]);
            // Relative to `xl/`, or absolute from the package root.
            let path = match target.strip_prefix('/') {
                Some(abs) => abs.to_string(),
                None => format!("xl/{}", target.trim_start_matches("./")),
            };
            Some((id, path))
        })
        .collect()
}

/// For each cell style (`cellXfs` index): whether its number format shows a date or a
/// time. A date cell holds a serial number; read without its style, 2026-01-02 was 46024.
/// How a cell style shows a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Shown {
    #[default]
    Number,
    /// A date, a time or both: the number is a serial day.
    Date,
    /// A length of time (`[h]:mm:ss`): hours go past 24 and it is not a day of the year.
    Elapsed,
}

static FMT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<numFmt\b[^>]*numFmtId="(\d+)"[^>]*formatCode="([^"]*)""#).unwrap()
});
static XFS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<cellXfs\b[^>]*>(.*?)</cellXfs>").unwrap());
static XF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<xf\b[^>]*>").unwrap());
static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bnumFmtId="(\d+)""#).unwrap());

/// Each cell style's number format id, in `cellXfs` order.
fn style_format_ids(xml: &str) -> Vec<u32> {
    let Some(xfs) = XFS.captures(xml) else {
        return Vec::new();
    };
    XF.find_iter(&xfs[1])
        .map(|xf| {
            NUM.captures(xf.as_str())
                .and_then(|n| n[1].parse().ok())
                .unwrap_or(0)
        })
        .collect()
}

/// What a cell style's number format shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CellKind {
    /// A date or a time.
    pub(crate) date: bool,
    pub(crate) percent: bool,
    /// Words as typed (`@`): an account number, a code.
    pub(crate) words: bool,
}

/// For each cell style (`cellXfs` index) what its number format shows. A filled-in form
/// puts a value in as a number only where the cell shows one.
pub(crate) fn style_kinds(xml: &str) -> Vec<CellKind> {
    let custom: std::collections::HashMap<u32, String> = FMT
        .captures_iter(xml)
        .filter_map(|c| Some((c[1].parse().ok()?, unescape(&c[2]))))
        .collect();
    let dates = date_styles(xml);
    style_format_ids(xml)
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            let date = dates.get(i).is_some_and(|s| *s != Shown::Number);
            let percent =
                matches!(id, 9 | 10) || custom.get(&id).is_some_and(|code| percent_code(code));
            let words = id == 49 || custom.get(&id).is_some_and(|code| code.trim() == "@");
            CellKind {
                date,
                percent,
                words,
            }
        })
        .collect()
}

/// For each cell style its number format's code; `None` for Excel's own ones that differ by
/// country (currency, accounting, dates).
pub(crate) fn style_codes(xml: &str) -> Vec<Option<String>> {
    let custom: std::collections::HashMap<u32, String> = FMT
        .captures_iter(xml)
        .filter_map(|c| Some((c[1].parse().ok()?, unescape(&c[2]))))
        .collect();
    style_format_ids(xml)
        .into_iter()
        .map(|id| {
            custom.get(&id).cloned().or_else(|| {
                let own = match id {
                    0 => "General",
                    1 => "0",
                    2 => "0.00",
                    3 => "#,##0",
                    4 => "#,##0.00",
                    9 => "0%",
                    10 => "0.00%",
                    49 => "@",
                    _ => return None,
                };
                Some(own.to_string())
            })
        })
        .collect()
}

/// A number format id the workbook has not taken (Excel's own go up to 163).
pub(crate) fn free_format_id(xml: &str) -> u32 {
    FMT.captures_iter(xml)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max()
        .map_or(164, |id| id.saturating_add(1).max(164))
}

/// A `%` in a number format, not in quotes or escaped.
fn percent_code(code: &str) -> bool {
    let mut quoted = false;
    let mut escaped = false;
    for c in code.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            '%' if !quoted => return true,
            _ => {}
        }
    }
    false
}

fn date_styles(xml: &str) -> Vec<Shown> {
    let custom: std::collections::HashMap<u32, Shown> = FMT
        .captures_iter(xml)
        .filter_map(|c| Some((c[1].parse().ok()?, date_code(&unescape(&c[2])))))
        .collect();
    style_format_ids(xml)
        .into_iter()
        .map(|id| {
            // Excel's built-in formats: 14-22 and 45-47, and the East Asian dates 27-36
            // and 50-58 (`yyyy"년" m"월" d"일"` in Korean Excel), which the file does not
            // spell out.
            match id {
                46 => Shown::Elapsed,
                14..=22 | 27..=36 | 45 | 47 | 50..=58 => Shown::Date,
                _ => custom.get(&id).copied().unwrap_or_default(),
            }
        })
        .collect()
}

/// For each cell style (`cellXfs` index): how its number format shows a plain number, when
/// it is one this reader can follow (see `NumShape`).
fn number_shapes(xml: &str) -> Vec<Option<NumShape>> {
    let custom: std::collections::HashMap<u32, String> = FMT
        .captures_iter(xml)
        .filter_map(|c| Some((c[1].parse().ok()?, unescape(&c[2]))))
        .collect();
    style_format_ids(xml)
        .into_iter()
        .map(|id| {
            // Excel's built-in number formats, which the file does not spell out (the
            // accounting ones, 41-44, without their padding and currency).
            let code = match id {
                1 => Some("0"),
                2 => Some("0.00"),
                3 | 37 | 38 | 41 | 42 => Some("#,##0"),
                4 | 39 | 40 | 43 | 44 => Some("#,##0.00"),
                9 => Some("0%"),
                10 => Some("0.00%"),
                _ => custom.get(&id).map(String::as_str),
            };
            code.and_then(NumShape::parse)
        })
        .collect()
}

/// How a number format shows a number: words before and after it, its decimals, its
/// thousands grouped, times 100 with `%`. Only the first section is read (a negative number
/// is shown with `-`). Formats this does not follow (scientific, fractions, text, a
/// thousands scale) give `None`: the cell keeps its bare value.
#[derive(Clone, Debug, PartialEq, Eq)]
struct NumShape {
    before: String,
    after: String,
    /// The digits shown before the point at the least: five for `00000`, with zeros in front.
    whole: usize,
    decimals: usize,
    /// Of the decimals, the last ones shown only where they are not zeros (`0.0##`).
    optional: usize,
    grouped: bool,
    percent: bool,
}

impl NumShape {
    fn parse(code: &str) -> Option<NumShape> {
        let (mut before, mut after) = (String::new(), String::new());
        let (mut decimals, mut grouped, mut percent) = (0_usize, false, false);
        let (mut optional, mut whole) = (0_usize, 0_usize);
        // In the digits; past them; after the decimal point.
        let (mut digits, mut past, mut point) = (false, false, false);
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            let words: Option<String> = match c {
                ';' => break,
                '"' => Some(chars.by_ref().take_while(|&d| d != '"').collect()),
                '\\' => chars.next().map(String::from),
                // `_x` is a space as wide as x; `*x` fills the cell with x.
                '_' | '*' => {
                    chars.next();
                    None
                }
                '[' => {
                    let inside: String = chars.by_ref().take_while(|&d| d != ']').collect();
                    // `[$₩-412]` is a currency with its locale; `[Red]` and `[>=100]` show
                    // nothing.
                    inside
                        .strip_prefix('$')
                        .map(|cur| cur.split('-').next().unwrap_or("").to_string())
                }
                '0' | '#' | '?' if !past => {
                    digits = true;
                    if point {
                        // As many as Excel takes; far more ended the app.
                        if decimals == 30 {
                            return None;
                        }
                        decimals += 1;
                        optional = if c == '#' { optional + 1 } else { 0 };
                    } else if c == '0' {
                        whole = (whole + 1).min(30);
                    }
                    None
                }
                '.' if !past && !point => {
                    point = true;
                    digits = true;
                    None
                }
                // Between digit places it groups thousands; after them it divides by 1,000.
                ',' if digits && !past && !point => {
                    if !matches!(chars.peek(), Some('0' | '#' | '?')) {
                        return None;
                    }
                    grouped = true;
                    None
                }
                '%' => {
                    percent = true;
                    Some("%".to_string())
                }
                '$' | '-' | '+' | '(' | ')' | ':' | ' ' | '/' | '!' | '&' | '\'' | '~' | '{'
                | '}' | '<' | '>' | '=' | '^' => Some(c.to_string()),
                // `원` or `₩` written bare.
                c if !c.is_ascii() => Some(c.to_string()),
                // `E+00`, `@`, `General`, a date's letters, digit places after words.
                _ => return None,
            };
            if let Some(w) = words {
                if digits {
                    past = true;
                    after.push_str(&w);
                } else {
                    before.push_str(&w);
                }
            }
        }
        digits.then_some(NumShape {
            before,
            after,
            whole,
            decimals,
            optional,
            grouped,
            percent,
        })
    }

    fn show(&self, value: f64) -> String {
        let v = if self.percent { value * 100.0 } else { value };
        // Halves away from zero, as Excel rounds what it shows.
        let scale = 10_f64.powi(self.decimals.min(15) as i32);
        let v = (v.abs() * scale).round() / scale * v.signum();
        let text = format!("{:.*}", self.decimals, v.abs());
        let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
        let int = &format!("{int:0>width$}", width = self.whole);
        let least = frac.len().saturating_sub(self.optional);
        let frac = &frac[..frac.trim_end_matches('0').len().max(least)];
        let int = if self.grouped {
            let n = int.len();
            int.chars()
                .enumerate()
                .flat_map(|(i, d)| {
                    let comma = i > 0 && (n - i) % 3 == 0;
                    comma.then_some(',').into_iter().chain(std::iter::once(d))
                })
                .collect()
        } else {
            int.to_string()
        };
        let sign = if v < 0.0 { "-" } else { "" };
        let point = if frac.is_empty() { "" } else { "." };
        format!("{sign}{}{int}{point}{frac}{}", self.before, self.after)
    }
}

/// A custom format code shows a date or time: d, m, y or h outside quotes and brackets
/// (`[Red]`, `"원"` and escapes are not date parts). `[h]`, `[mm]` or `[ss]` make it a
/// length of time.
fn date_code(code: &str) -> Shown {
    let mut quoted = false;
    let mut bracket: Option<String> = None;
    let mut escaped = false;
    let mut date = false;
    for c in code.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = Some(String::new()),
            ']' if !quoted => {
                let inside = bracket.take().unwrap_or_default().to_ascii_lowercase();
                if !inside.is_empty() && inside.chars().all(|c| matches!(c, 'h' | 'm' | 's')) {
                    return Shown::Elapsed;
                }
            }
            c if bracket.is_some() => {
                if let Some(b) = bracket.as_mut() {
                    b.push(c);
                }
            }
            'd' | 'D' | 'm' | 'M' | 'y' | 'Y' | 'h' | 'H' if !quoted => date = true,
            _ => {}
        }
    }
    if date { Shown::Date } else { Shown::Number }
}

/// A length of time in days as hours, minutes and seconds (`36:00:00`).
fn elapsed(days: f64) -> Option<String> {
    if !days.is_finite() || days.abs() > 1e9 {
        return None;
    }
    let secs = (days * 86_400.0).round() as i64;
    let sign = if secs < 0 { "-" } else { "" };
    let secs = secs.unsigned_abs();
    Some(format!(
        "{sign}{}:{:02}:{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    ))
}

/// An Excel serial day as a date (and time when it has one).
fn excel_date(serial: f64, base_1904: bool) -> Option<String> {
    if !serial.is_finite() || !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    // 1900 system: day 1 is 1900-01-01 with Excel's phantom 1900-02-29, so from 1900-03-01
    // on, day n is 1899-12-30 + n.
    let epoch = if base_1904 {
        chrono::NaiveDate::from_ymd_opt(1904, 1, 1)?
    } else {
        chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?
    };
    let days = serial.floor();
    let secs = ((serial - days) * 86_400.0).round() as i64;
    let date = epoch.checked_add_signed(chrono::Duration::days(days as i64))?;
    let time = chrono::NaiveTime::from_num_seconds_from_midnight_opt((secs.min(86_399)) as u32, 0)?;
    // Day 0 with a time is a time alone, in a 1904 workbook too (where day 0 is also
    // 1904-01-01): a "12:00" cell read as "1904-01-01 12:00:00".
    Some(match (days == 0.0, secs) {
        (true, s) if s > 0 => time.format("%H:%M:%S").to_string(),
        (_, 0) => date.format("%Y-%m-%d").to_string(),
        _ => format!("{} {}", date.format("%Y-%m-%d"), time.format("%H:%M:%S")),
    })
}

/// The words of cells joined down a column, in each of their rows: `서울` beside the first of
/// its three shops was the group of that one only. A number is not repeated: it would be
/// added up as often.
fn fill_down(read: &mut SheetLines, xml: &str, room: &mut Budget) {
    for m in merged_cells(xml).iter().filter(|m| m.rows.0 < m.rows.1) {
        let (span, col) = (rows_of(&read.places, m), m.cols.0);
        let first = read.rows.get(span.start).and_then(|r| r.get(col)).cloned();
        let Some(words) = first.filter(|_| read.places[span.start] == m.rows.0) else {
            continue;
        };
        if words.trim().is_empty() || crate::dataprof::number(&words).is_some() {
            continue;
        }
        for row in &mut read.rows[span.start + 1..span.end] {
            if row.is_empty() || row.get(col).is_some_and(|c| !c.is_empty()) {
                continue;
            }
            if !room.take(words.len() + col) {
                return;
            }
            if row.len() <= col {
                row.resize(col + 1, String::new());
            }
            row[col].clone_from(&words);
        }
    }
}

/// The sheet's rows as tab-separated lines, as far as `room` allows; false with them when
/// it ran out (the rest of the sheet is not read). The empty rows between them stay, as many
/// as `sheet_lines` gives: they part two tables on one sheet.
fn sheet_rows(
    xml: &str,
    shared: &[String],
    dates: &[Shown],
    codes: &[Option<NumShape>],
    base_1904: bool,
    room: &mut Budget,
) -> (String, bool) {
    let mut read = sheet_lines(xml, shared, dates, Some(codes), base_1904, room);
    fill_down(&mut read, xml, room);
    let all = read.all;
    let mut out = String::new();
    for line in read.rows {
        if line.is_empty() {
            out.push('\n');
            continue;
        }
        // A line break (Alt+Enter) or tab in a cell would split the row or its columns
        // in this tab text: a space keeps the cell where it is.
        let line: Vec<String> = line
            .into_iter()
            .map(|value| {
                if value.contains(['\n', '\r', '\t']) {
                    value
                        .split(['\n', '\r', '\t'])
                        .filter(|p| !p.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    value
                }
            })
            .collect();
        if line.iter().any(|c| !c.is_empty()) {
            out.push_str(line.join("\t").trim_end_matches('\t'));
            out.push('\n');
        }
    }
    (out, all)
}

/// The sheet's rows of cells, as far as `room` allows; false with them when it ran out.
/// With `shapes`, a number is shown as its cell's number format shows it.
fn sheet_cells(
    xml: &str,
    shared: &[String],
    dates: &[Shown],
    shapes: Option<&[Option<NumShape>]>,
    base_1904: bool,
    room: &mut Budget,
) -> (Vec<Vec<String>>, bool) {
    let mut read = sheet_lines(xml, shared, dates, shapes, base_1904, room);
    read.rows.retain(|r| !r.is_empty());
    (read.rows, read.all)
}

/// A number as the file has it, without what its 17 digits add: Excel shows 15, and 1.1 was
/// read as `1.1000000000000001`.
fn plain_number(raw: &str) -> String {
    let digits = raw.bytes().filter(u8::is_ascii_digit).count();
    let long = raw.contains('.') && digits > 15;
    if !long && !raw.contains(['e', 'E']) {
        return raw.to_string();
    }
    let shown = raw.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let shown = shown.and_then(|v| format!("{v:.14e}").parse::<f64>().ok());
    match shown {
        Some(v) if v == 0.0 || (1e-9..1e21).contains(&v.abs()) => v.to_string(),
        _ => raw.to_string(),
    }
}

/// What a sheet was read to.
struct SheetLines {
    /// Its rows of cells, empty ones between them.
    rows: Vec<Vec<String>>,
    /// Each one's number on the sheet.
    places: Vec<u64>,
    /// False when the room ran out: the rest was not read.
    all: bool,
}

/// `sheet_cells` with the empty rows between them: as many as there are, up to two (two part
/// tables where one may only space them, see `dataprof::tables_of`).
fn sheet_lines(
    xml: &str,
    shared: &[String],
    dates: &[Shown],
    shapes: Option<&[Option<NumShape>]>,
    base_1904: bool,
    room: &mut Budget,
) -> SheetLines {
    static FORMULA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<f\b[^>]*?(?:/>|>(.*?)</f>)").unwrap());
    static ROW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<row\b([^>]*?)(?:/>|>(.*?)</row>)").unwrap());
    static PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\br="(\d+)""#).unwrap());
    static CELL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<c\b([^>]*?)(?:/>|>(.*?)</c>)").unwrap());
    static REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\br="([A-Z]+)"#).unwrap());
    static TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bt="([A-Za-z]+)""#).unwrap());
    static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bs="(\d+)""#).unwrap());
    static VALUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<v\b[^>]*>(.*?)</v>").unwrap());
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut places: Vec<u64> = Vec::new();
    // The number of the last row with something in it, and of the row being read.
    let (mut last, mut at) = (0_u64, 0_u64);
    for row in ROW.captures_iter(xml) {
        let place = PLACE.captures(&row[1]).and_then(|p| p[1].parse().ok());
        at = place.unwrap_or(at + 1);
        let cells = row.get(2).map_or("", |m| m.as_str());
        let mut line: Vec<String> = Vec::new();
        for cell in CELL.captures_iter(cells) {
            let attrs = &cell[1];
            let body = cell.get(2).map_or("", |m| m.as_str());
            let raw = VALUE.captures(body).map(|v| unescape(&v[1]));
            let kind = TYPE.captures(attrs).map(|t| t[1].to_string());
            let shared_one = || {
                raw.as_deref()
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|i| shared.get(i))
            };
            // Counted before it is copied: the copy itself is what grew without end.
            let pad = REF
                .captures(attrs)
                .map_or(0, |r| column_index(&r[1]).saturating_sub(line.len()));
            let size = match kind.as_deref() {
                Some("s") => shared_one().map_or(0, String::len),
                _ => body.len(),
            };
            if !room.take(size + pad + 1) {
                return SheetLines {
                    rows: out,
                    places,
                    all: false,
                };
            }
            // A formula whose result the file does not hold (a program wrote it and no
            // spreadsheet has opened it since) is shown as what it is: as an empty cell,
            // nobody knew that something was missing.
            let formula = (raw.is_none() && kind.as_deref() != Some("inlineStr"))
                .then(|| FORMULA.captures(body))
                .flatten()
                .map(|f| {
                    let words = f.get(1).map_or(String::new(), |m| unescape(m.as_str()));
                    format!(
                        "={}",
                        if words.trim().is_empty() {
                            "…"
                        } else {
                            &words
                        }
                    )
                });
            let value = match kind.as_deref() {
                _ if formula.is_some() => formula.unwrap_or_default(),
                Some("s") => shared_one().cloned().unwrap_or_default(),
                Some("inlineStr") => string_text(body),
                Some("b") => match raw.as_deref() {
                    Some("1") => "TRUE".to_string(),
                    Some("0") => "FALSE".to_string(),
                    _ => String::new(),
                },
                // A number in a date-formatted cell is a serial day.
                None | Some("n") => {
                    let style = STYLE
                        .captures(attrs)
                        .and_then(|s| s[1].parse::<usize>().ok());
                    let shown = style
                        .and_then(|s| dates.get(s).copied())
                        .unwrap_or_default();
                    let raw = raw.unwrap_or_default();
                    let value = raw.parse::<f64>().ok();
                    match shown {
                        Shown::Number => shapes
                            .and_then(|all| all.get(style?)?.as_ref())
                            .zip(value)
                            .map(|(shape, v)| shape.show(v)),
                        Shown::Date => value.and_then(|v| excel_date(v, base_1904)),
                        Shown::Elapsed => value.and_then(elapsed),
                    }
                    .unwrap_or_else(|| plain_number(&raw))
                }
                _ => raw.unwrap_or_default(),
            };
            // A cell's place comes from its reference: empty cells may be left out of the file.
            if let Some(column) = REF.captures(attrs).map(|r| column_index(&r[1])) {
                while line.len() < column {
                    line.push(String::new());
                }
            }
            line.push(value);
        }
        if line.iter().any(|c| !c.is_empty()) {
            if !out.is_empty() {
                let empty = at.saturating_sub(last + 1).min(2);
                out.extend((0..empty).map(|_| Vec::new()));
                places.extend((1..=empty).map(|n| last + n));
            }
            last = at;
            out.push(line);
            places.push(at);
        }
    }
    SheetLines {
        rows: out,
        places,
        all: true,
    }
}

/// 0 for A, 25 for Z, 26 for AA. Capped, so a bad file can't ask for a huge row.
fn column_index(letters: &str) -> usize {
    letters
        .bytes()
        .fold(0_usize, |n, b| n * 26 + usize::from(b - b'A') + 1)
        .saturating_sub(1)
        .min(1024)
}

impl crate::state::App {
    /// Adds picked files to a node: duplicates are skipped, and a file of a type it can't
    /// read, or past the node's limit, is left out with the reason on the status line.
    pub(crate) fn attach_files(&mut self, id: usize, paths: Vec<String>) {
        let lang = self.config.lang;
        let mut note = None;
        let mut added = 0;
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            // A speech-to-text node takes recordings only; every other node none.
            let wants_audio = node.mode == crate::node::NodeMode::Transcribe;
            for path in paths {
                let audio = kind_of(&path) == Kind::Audio;
                if let Some(why) = refusal(&path) {
                    note = Some(format!("{}: {}", file_name(&path), t(lang, why)));
                } else if audio && !wants_audio {
                    note = Some(format!("{}: {}", file_name(&path), t(lang, AUDIO_REFUSAL)));
                } else if wants_audio && !audio {
                    note = Some(format!(
                        "{}: {}",
                        file_name(&path),
                        t(lang, "음성 → 텍스트 노드는 녹음 파일만 받습니다")
                    ));
                } else if node.attachments.contains(&path) {
                    continue;
                } else if node.attachments.len() >= MAX_ATTACHMENTS {
                    note = Some(
                        t(lang, "첨부는 한 노드에 {n}개까지입니다.")
                            .replace("{n}", &MAX_ATTACHMENTS.to_string()),
                    );
                } else {
                    node.attachments.push(path);
                    added += 1;
                }
            }
        }
        self.status = note.unwrap_or_else(|| {
            t(lang, "파일 {n}개를 첨부했습니다. 실행하면 함께 분석합니다.")
                .replace("{n}", &added.to_string())
        });
        self.touched.insert(id);
        self.dirty = true;
    }
}

impl crate::state::App {
    /// Data files dropped on the canvas: onto a card that takes files they attach to it;
    /// elsewhere (or onto a card that does not) one new data analysis node gets them all,
    /// at `at` (canvas coordinates) when the drop point is known. When it is not, the card
    /// that has nothing to read yet is the one they were meant for.
    pub(crate) fn drop_data_files(
        &mut self,
        paths: Vec<String>,
        hit: Option<usize>,
        at: Option<[f32; 2]>,
    ) {
        let lang = self.config.lang;
        // Recordings make (or go to) a speech-to-text node instead.
        let audio = !paths.is_empty() && paths.iter().all(|p| kind_of(p) == Kind::Audio);
        let mode = if audio {
            crate::node::NodeMode::Transcribe
        } else {
            crate::node::NodeMode::DataProfile
        };
        let target = hit.filter(|id| {
            self.nodes.iter().any(|n| {
                n.id == *id
                    && n.mode.takes_files()
                    && (audio == (n.mode == crate::node::NodeMode::Transcribe))
            })
        });
        let empty = |n: &&crate::node::PromptNode| {
            n.mode == mode && n.attachments.is_empty() && n.inputs.is_empty()
        };
        let empty: Vec<usize> = self.nodes.iter().filter(empty).map(|n| n.id).collect();
        let target = target.or_else(|| match empty.as_slice() {
            _ if at.is_some() => None,
            [one] => Some(*one),
            many => many.iter().copied().find(|id| self.selected.contains(id)),
        });
        if let Some(id) = target {
            self.push_undo();
            self.attach_files(id, paths);
            return;
        }
        let id = self.next_id;
        let title = match paths.as_slice() {
            [one] => file_name(one),
            _ if audio => t(lang, "음성 → 텍스트").to_string(),
            _ => t(lang, "데이터 분석").to_string(),
        };
        // add_node takes the undo snapshot itself.
        self.add_node(title, String::new(), true);
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.mode = mode;
            if let Some(pos) = at {
                node.pos = pos;
            }
        }
        self.attach_files(id, paths);
        self.status = if audio {
            t(
                lang,
                "음성 → 텍스트 노드를 만들었습니다. 실행하면 녹음을 받아 적습니다.",
            )
        } else {
            t(
                lang,
                "데이터 분석 노드를 만들었습니다. 실행하면 파일의 통계를 계산합니다.",
            )
        }
        .to_string();
        self.mark_dirty();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A real (deflate-compressed) zip holding `files`.
    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            out.start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// A folder of the test thread's own, removed with everything in it when the thread
    /// ends (each test runs on a thread of its own): left behind, a full run kept about
    /// 30 MB of test files in the temp folder every time.
    pub(crate) struct TestDir(pub(crate) std::path::PathBuf);

    impl TestDir {
        pub(crate) fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "symphony-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    thread_local! {
        static DIR: TestDir = TestDir::new("attach");
    }

    fn temp(name: &str, bytes: &[u8]) -> String {
        DIR.with(|dir| {
            let path = dir.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.display().to_string()
        })
    }

    /// The test folder goes when its guard does, files and all.
    #[test]
    fn the_test_folder_is_removed_with_its_guard() {
        let dir = TestDir::new("attach-guard");
        let path = dir.0.clone();
        std::fs::write(path.join("a.txt"), "x").unwrap();
        drop(dir);
        assert!(!path.exists(), "{}", path.display());
        // The thread's own folder ends with the thread.
        let seen = std::thread::spawn(|| std::path::PathBuf::from(temp("b.txt", b"y")))
            .join()
            .unwrap();
        assert!(!seen.exists() && !seen.parent().unwrap().exists());
    }

    /// Repro 2026-12-12 R5: one shared string named by every cell was copied per cell
    /// (and the cells padded to their columns) before any limit applied: a 2 KB workbook
    /// came to 117 MB of text. What a sheet expands to is held to a budget, and the cut
    /// is said in the text.
    #[test]
    fn repro_1212_05_xlsx_shared_string_amplification() {
        let big = "A".repeat(600 * 1024);
        let shared = format!(
            r#"<?xml version="1.0"?><sst xmlns="x" count="1" uniqueCount="1"><si><t>{big}</t></si></sst>"#
        );
        let mut rows = String::new();
        for r in 1..=200 {
            rows.push_str(&format!(
                r#"<row r="{r}"><c r="A{r}" t="s"><v>0</v></c></row>"#
            ));
        }
        let sheet = format!(
            r#"<?xml version="1.0"?><worksheet xmlns="x"><sheetData>{rows}</sheetData></worksheet>"#
        );
        let workbook = r#"<?xml version="1.0"?><workbook xmlns="x"><sheets><sheet name="S" sheetId="1"/></sheets></workbook>"#;
        let bytes = zip_of(&[
            ("xl/workbook.xml", workbook),
            ("xl/sharedStrings.xml", &shared),
            ("xl/worksheets/sheet1.xml", &sheet),
        ]);
        let file_kb = bytes.len() / 1024;
        match text_of("amp.xlsx", &bytes) {
            Err(_) => {}
            Ok(text) => {
                assert!(
                    text.len() < 5 * 1024 * 1024,
                    "a {file_kb} KB xlsx unpacked to {} MB of text",
                    text.len() / 1024 / 1024
                );
                assert!(text.contains("앞 4MB만 읽었습니다"), "the cut is said");
                // On a line of its own, as the data analysis finds it.
                assert!(
                    text.lines().any(is_cut_notice),
                    "the cut is no line of its own"
                );
            }
        }
        // Columns far to the right pad within the budget too.
        let wide: String = (1..=5_000)
            .map(|r| format!(r#"<row r="{r}"><c r="ZZZ{r}"><v>1</v></c></row>"#))
            .collect();
        let bytes = zip_of(&[
            ("xl/workbook.xml", workbook),
            (
                "xl/worksheets/sheet1.xml",
                &format!("<sheetData>{wide}</sheetData>"),
            ),
        ]);
        let text = text_of("wide.xlsx", &bytes).unwrap();
        assert!(text.len() <= MAX_OFFICE_TEXT + 100, "{}", text.len());
    }

    /// A file's size is asked before it is read: a file too large is refused without
    /// reading it (the knowledge index read every file whole, then checked).
    #[test]
    fn a_file_too_large_is_refused_before_it_is_read() {
        let path = std::path::PathBuf::from(temp("huge.txt", b""));
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_TEXT_BYTES + 1)
            .unwrap();
        let err = read_capped(&path, MAX_TEXT_BYTES).unwrap_err();
        assert!(err.contains("MB보다 큽니다"), "{err}");
        assert_eq!(max_bytes("a.xlsx"), MAX_OFFICE_BYTES);
        assert_eq!(max_bytes("a.csv"), MAX_TEXT_BYTES);
        let small = std::path::PathBuf::from(temp("small.txt", b"abc"));
        assert_eq!(read_capped(&small, 3).unwrap(), b"abc");
        let mut budget = Budget::new(5);
        assert!(budget.take(3) && !budget.take(3) && budget.take(2) && !budget.take(1));
    }

    fn request() -> LlmRequest {
        LlmRequest::new("분석".to_string(), Vec::new(), "m".to_string())
    }

    #[test]
    fn text_encodings_decode() {
        assert_eq!(decode("한글".as_bytes()).unwrap(), "한글");
        assert_eq!(decode(b"\xEF\xBB\xBFabc").unwrap(), "abc");
        // What Excel saves a Korean CSV as.
        assert_eq!(
            decode(&[0xC7, 0xD1, 0xB1, 0xDB, b',', b'1']).unwrap(),
            "한글,1"
        );
        let le = [0xFF, 0xFE, 0x5C, 0xD5];
        assert_eq!(decode(&le).unwrap(), "한");
        assert_eq!(decode(&[0xFE, 0xFF, 0xD5, 0x5C]).unwrap(), "한");
        assert!(decode(b"MZ\0\0binary").is_err(), "a NUL means not text");
    }

    #[test]
    fn word_keeps_paragraphs_tabs_and_entities() {
        let doc = r#"<w:document><w:body>
            <w:p><w:r><w:t>첫 &amp; 줄</w:t></w:r><w:r><w:tab/><w:t xml:space="preserve">탭 뒤</w:t></w:r></w:p>
            <w:p/>
            <w:p><w:r><w:t>둘째</w:t></w:r><w:r><w:br/><w:t>&#54620;&#xAE00;</w:t></w:r></w:p>
            </w:body></w:document>"#;
        let bytes = zip_of(&[("word/document.xml", doc)]);
        let text = office_text(&bytes, Office::Word).unwrap();
        assert_eq!(text, "첫 & 줄\t탭 뒤\n\n둘째\n한글\n");
    }

    /// Parts are capped together, not only one by one: many big slides are refused, not
    /// unpacked until memory runs out.
    #[test]
    fn a_document_of_many_big_parts_is_refused() {
        let big = format!(
            "<p:sld><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:sld>",
            "가".repeat(150_000)
        );
        let names: Vec<String> = (1..=4)
            .map(|i| format!("ppt/slides/slide{i}.xml"))
            .collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), big.as_str())).collect();
        let err = office_text(&zip_of(&files), Office::Slides).unwrap_err();
        assert!(err.contains("너무 큽니다"), "{err}");
        // One of them is fine.
        assert!(office_text(&zip_of(&files[..1]), Office::Slides).is_ok());
    }

    #[test]
    fn slides_and_hangul_come_in_number_order() {
        let slide = |t: &str| format!("<p:sld><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>");
        let (two, ten) = (slide("둘"), slide("열"));
        let bytes = zip_of(&[
            ("ppt/slides/slide10.xml", ten.as_str()),
            ("ppt/slides/slide2.xml", two.as_str()),
            ("ppt/slides/_rels/slide2.xml.rels", "<x/>"),
        ]);
        assert_eq!(
            office_text(&bytes, Office::Slides).unwrap(),
            "[슬라이드 2]\n둘\n\n[슬라이드 10]\n열\n\n"
        );
        let bytes = zip_of(&[(
            "Contents/section0.xml",
            "<hs:sec><hp:p><hp:run><hp:t>한글 문서</hp:t></hp:run></hp:p></hs:sec>",
        )]);
        assert_eq!(
            office_text(&bytes, Office::Hangul).unwrap(),
            "[구역 0]\n한글 문서\n\n"
        );
    }

    #[test]
    fn excel_reads_every_kind_of_cell_in_place() {
        let sheet = r#"<worksheet><sheetData>
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
            <row r="2"><c r="A2"><v>12.5</v></c><c r="B2" t="b"><v>1</v></c>
                <c r="C2" t="inlineStr"><is><t>글</t></is></c><c r="D2"/></row>
            <row r="3"><c r="A3"/></row>
            </sheetData></worksheet>"#;
        let bytes = zip_of(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="매출 &amp; 비용" sheetId="1"/></sheets></workbook>"#,
            ),
            (
                "xl/sharedStrings.xml",
                "<sst><si><t>이름</t></si><si><r><t>금</t></r><r><t>액</t></r></si></sst>",
            ),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        assert_eq!(
            office_text(&bytes, Office::Excel).unwrap(),
            "[시트 매출 & 비용]\n이름\t\t금액\n12.5\tTRUE\t글\n\n"
        );
    }

    /// Repro (2026-11-25 analysis D1): a cell with a line break (Alt+Enter) ends its row
    /// early, so the data profile shifted every column after it.
    #[test]
    fn repro_1125_d1_a_cell_with_a_line_break_stays_in_its_row() {
        let sheet = "<worksheet><sheetData>\
            <row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>매출\n(원)</t></is></c>\
            <c r=\"B1\" t=\"inlineStr\"><is><t>수량</t></is></c></row>\
            <row r=\"2\"><c r=\"A2\"><v>100</v></c><c r=\"B2\"><v>3</v></c></row>\
            </sheetData></worksheet>";
        let bytes = zip_of(&[
            ("xl/workbook.xml", r#"<sheet name="S"/>"#),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let text = office_text(&bytes, Office::Excel).unwrap();
        let tables =
            crate::dataprof::tables_from_text(crate::i18n::Lang::Ko, "b.xlsx", &text, false);
        assert_eq!(tables.len(), 1, "{text:?}");
        assert_eq!(tables[0].header.len(), 2, "{:?}", tables[0]);
        assert_eq!(
            tables[0].rows,
            vec![vec!["100".to_string(), "3".to_string()]]
        );
    }

    /// D2, D7 (2026-11-25): sheets follow their relationship ids (a chart sheet between
    /// two worksheets named the wrong one and dropped the last), and a date-formatted
    /// number is a date, not its serial.
    #[test]
    fn excel_follows_sheet_ids_and_reads_dates() {
        let rels = r#"<Relationships>
            <Relationship Id="rId1" Type="x/worksheet" Target="worksheets/sheet1.xml"/>
            <Relationship Id="rId2" Type="x/chartsheet" Target="chartsheets/sheet1.xml"/>
            <Relationship Id="rId3" Type="x/worksheet" Target="/xl/worksheets/sheet2.xml"/>
            </Relationships>"#;
        let workbook = r#"<workbook><sheets>
            <sheet name="Data" sheetId="1" r:id="rId1"/>
            <sheet name="Chart1" sheetId="2" r:id="rId2"/>
            <sheet name="Summary" sheetId="3" r:id="rId3"/>
            </sheets></workbook>"#;
        let styles = r##"<styleSheet><numFmts count="2">
            <numFmt numFmtId="164" formatCode="yyyy&quot;년&quot; m&quot;월&quot; d&quot;일&quot;"/>
            <numFmt numFmtId="165" formatCode="#,##0&quot;원&quot;;[Red]-#,##0"/>
            </numFmts><cellXfs count="4">
            <xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/>
            <xf numFmtId="46"/>
            </cellXfs></styleSheet>"##;
        let data = r#"<sheetData>
            <row r="1"><c r="A1" s="1"><v>46024</v></c><c r="B1" s="2"><v>46024.5</v></c>
            <c r="C1" s="3"><v>46024</v></c><c r="D1"><v>46024</v></c>
            <c r="E1" s="4"><v>1.5</v></c></row></sheetData>"#;
        let bytes = zip_of(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", data),
            ("xl/chartsheets/sheet1.xml", "<chartsheet/>"),
            (
                "xl/worksheets/sheet2.xml",
                r#"<row r="1"><c r="A1"><v>7</v></c></row>"#,
            ),
        ]);
        assert_eq!(
            office_text(&bytes, Office::Excel).unwrap(),
            "[시트 Data]\n2026-01-02\t2026-01-02 12:00:00\t46024\t46024\t36:00:00\n\n[시트 Summary]\n7\n\n"
        );
        assert_eq!(date_code("yyyy-mm-dd"), Shown::Date);
        assert_eq!(date_code("h:mm"), Shown::Date);
        assert_eq!(date_code("[Red]#,##0"), Shown::Number);
        assert_eq!(
            date_code("#,##0\"일\""),
            Shown::Number,
            "a quoted d is text"
        );
        // K5/K6 (2026-11-25 evening): lengths of time, and Korean Excel's built-in dates.
        assert_eq!(date_code("[h]:mm"), Shown::Elapsed);
        assert_eq!(date_code("[mm]:ss"), Shown::Elapsed);
        assert_eq!(date_code("[Red][h]:mm"), Shown::Elapsed);
        assert_eq!(elapsed(1.5).as_deref(), Some("36:00:00"));
        assert_eq!(excel_date(0.5, true).as_deref(), Some("12:00:00"));
        let styles = r#"<styleSheet><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="46"/><xf numFmtId="31"/><xf numFmtId="57"/></cellXfs></styleSheet>"#;
        assert_eq!(
            date_styles(styles),
            vec![Shown::Number, Shown::Elapsed, Shown::Date, Shown::Date]
        );
        assert_eq!(excel_date(1.0, true).as_deref(), Some("1904-01-02"));
    }

    /// A table read from a workbook shows its numbers as the cells' formats show them.
    #[test]
    fn number_formats_show_numbers_as_excel_does() {
        let shown = |code: &str, v: f64| NumShape::parse(code).map(|s| s.show(v));
        // B19: more decimals than Rust writes out ended the app.
        assert_eq!(shown(&format!("0.{}", "0".repeat(70_000)), 1.5), None);
        assert_eq!(shown("#,##0", 1234567.0).as_deref(), Some("1,234,567"));
        assert_eq!(shown("#,##0.00", 1200.5).as_deref(), Some("1,200.50"));
        assert_eq!(shown("#,##0\"원\"", 4000.0).as_deref(), Some("4,000원"));
        assert_eq!(shown("0.0%", 0.125).as_deref(), Some("12.5%"));
        assert_eq!(shown("0%", 0.07).as_deref(), Some("7%"));
        assert_eq!(shown("\"$\"#,##0.00", 3.5).as_deref(), Some("$3.50"));
        assert_eq!(shown("\"₩\"#,##0", -1500.0).as_deref(), Some("-₩1,500"));
        // A currency with its locale, padding and fill, a colour for negatives.
        assert_eq!(
            shown("_-[$₩-412]* #,##0_-;-[$₩-412]* #,##0_-", 1200.0).as_deref(),
            Some("₩1,200")
        );
        assert_eq!(shown("#,##0;[Red]-#,##0", 5.0).as_deref(), Some("5"));
        // Halves away from zero, as Excel shows them.
        assert_eq!(shown("0", 2.5).as_deref(), Some("3"));
        assert_eq!(shown("0", -0.2).as_deref(), Some("0"));
        assert_eq!(shown("0", 123456789012.0).as_deref(), Some("123456789012"));
        // What it does not follow keeps the bare value.
        for code in ["General", "@", "0.00E+00", "# ?/?", "#,##0,", "yyyy-mm-dd"] {
            assert_eq!(NumShape::parse(code), None, "{code}");
        }
        let styles = r##"<styleSheet><numFmts count="1"><numFmt numFmtId="165" formatCode="#,##0&quot;원&quot;"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="3"/><xf numFmtId="165"/><xf numFmtId="10"/></cellXfs></styleSheet>"##;
        let shapes = number_shapes(styles);
        let show = |i: usize, v: f64| shapes[i].as_ref().map(|s| s.show(v));
        assert_eq!(show(0, 1.0), None);
        assert_eq!(show(1, 1200.0).as_deref(), Some("1,200"));
        assert_eq!(show(2, 4000.0).as_deref(), Some("4,000원"));
        assert_eq!(show(3, 0.12345).as_deref(), Some("12.35%"));
    }

    #[test]
    fn a_workbook_of_numbers_needs_no_shared_strings() {
        let bytes = zip_of(&[
            ("xl/workbook.xml", r#"<sheet name="S"/>"#),
            (
                "xl/worksheets/sheet1.xml",
                r#"<row r="1"><c r="B1"><v>7</v></c></row>"#,
            ),
        ]);
        assert_eq!(
            office_text(&bytes, Office::Excel).unwrap(),
            "[시트 S]\n\t7\n\n"
        );
    }

    #[test]
    fn a_broken_document_is_an_error_not_a_panic() {
        assert!(office_text(b"not a zip", Office::Word).is_err());
        let empty = zip_of(&[("other.xml", "<x/>")]);
        assert!(office_text(&empty, Office::Word).is_err());
        assert!(office_text(&empty, Office::Excel).is_err());
        assert!(office_text(&empty, Office::Slides).is_err());
    }

    #[test]
    fn files_reach_the_request_by_kind() {
        let csv = temp("표.csv", "a,b\n1,2".as_bytes());
        let png = temp("그림.png", b"\x89PNG");
        let pdf = temp("보고서.pdf", b"%PDF-1.7");
        let mut req = request();
        let cuts = add_to(&mut req, &[csv, png, pdf]).unwrap();
        assert!(cuts.is_empty());
        assert_eq!(
            req.context,
            vec![ContextBlock::new("file:표.csv", "a,b\n1,2")]
        );
        assert_eq!(req.images.len(), 1);
        assert_eq!(req.documents.len(), 1);
        assert_eq!(req.documents[0].name, "보고서.pdf");
        assert_eq!(req.documents[0].media_type, "application/pdf");
        assert_eq!(req.documents[0].data, crate::llm::base64(b"%PDF-1.7"));
    }

    /// A file that can't be used stops the run and says which: never a silent partial analysis.
    #[test]
    fn an_unreadable_file_stops_the_run_by_name() {
        let gone = "C:/없는/폴더/사라진.txt".to_string();
        let err = add_to(&mut request(), &[gone]).unwrap_err();
        assert!(err.contains("사라진.txt"), "{err}");
        let binary = temp("데이터.bin", b"\0\0\0");
        assert!(
            add_to(&mut request(), &[binary])
                .unwrap_err()
                .contains("데이터.bin")
        );
        let blank = temp("빈.txt", b"  \n");
        assert!(
            add_to(&mut request(), &[blank])
                .unwrap_err()
                .contains("빈.txt")
        );
        let old = temp("옛.hwp", b"x");
        assert!(add_to(&mut request(), &[old]).unwrap_err().contains("hwpx"));
    }

    /// Past the limits the model and the caller both learn what was left out, and multi-byte
    /// text is cut on a character.
    #[test]
    fn long_files_are_cut_and_say_so() {
        let long = "가".repeat(MAX_FILE_CHARS + 5);
        let path = temp("긴.txt", long.as_bytes());
        let mut req = request();
        let cuts = add_to(&mut req, &[path]).unwrap();
        assert_eq!(
            cuts,
            vec![Cut {
                name: "긴.txt".to_string(),
                total: MAX_FILE_CHARS + 5,
                kept: MAX_FILE_CHARS,
            }]
        );
        let text = &req.context[0].text;
        assert!(text.contains("잘렸습니다"), "the model is told");
        assert_eq!(text.chars().filter(|c| *c == '가').count(), MAX_FILE_CHARS);
    }

    /// The node total: the third big file gets what is left, a later one nothing.
    #[test]
    fn the_node_total_is_shared_between_files() {
        let big = "a".repeat(MAX_FILE_CHARS);
        let paths: Vec<String> = (0..3)
            .map(|i| temp(&format!("{i}.txt"), big.as_bytes()))
            .collect();
        let mut req = request();
        let cuts = add_to(&mut req, &paths).unwrap();
        assert_eq!(req.context.len(), 2);
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].kept, 0, "nothing left for the third");
    }

    #[test]
    fn too_many_images_or_too_large_files_are_refused() {
        let img: Vec<String> = (0..MAX_IMAGES + 1)
            .map(|i| temp(&format!("{i}.png"), b"x"))
            .collect();
        assert!(add_to(&mut request(), &img).unwrap_err().contains("이미지"));
        let huge = temp("큰.pdf", &vec![0; MAX_PDF_BYTES as usize + 1]);
        assert!(add_to(&mut request(), &[huge]).unwrap_err().contains("MB"));
        let half = vec![0; MAX_PDF_BYTES as usize / 2 + 1];
        let two = vec![temp("반1.pdf", &half), temp("반2.pdf", &half)];
        assert!(add_to(&mut request(), &two).unwrap_err().contains("합쳐서"));
    }

    #[test]
    fn huge_columns_are_capped() {
        assert_eq!(column_index("A"), 0);
        assert_eq!(column_index("Z"), 25);
        assert_eq!(column_index("AA"), 26);
        assert_eq!(column_index("ZZZZZZZZ"), 1024);
    }
}
