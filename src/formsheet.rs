//! Company Excel forms filled in (`formfill`): the places in cells, repeated rows and
//! tables, text boxes, chart titles, notes and page headers. Where a form leaves too few
//! empty rows for its items, rows are put in as Excel does it: what is below moves, and
//! every reference to it with it (formulas on every sheet, names, print areas, rules,
//! filters, tables, notes, pictures, charts). Joined cells are filled where they show.
//! The formulas the values reach are worked out again (`sheetcalc`) and their results
//! kept in the file.

use crate::formfill::{
    DRAWN, Dialect, J, NOTES, Part, Report, Values, fill_runs, mark, places, resolve, set_text,
    stray, text_of,
};
use crate::officeread::{attr, unescape};
use crate::sheetcalc::{
    Area, Reach, Results, Rows, Unknown, Val, cell_ref, col_name, grown, moved_refs, names_in,
    pieces, shared_from, worked_out,
};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

/// Rows and columns Excel has.
const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;

const TOO_BIG: &str = "파일이 너무 큽니다";

#[derive(Clone)]
struct Cell {
    attrs: String,
    body: String,
    /// Filled in, or made for an item: not looked at for places again.
    changed: bool,
}

#[derive(Clone)]
struct Row {
    attrs: String,
    cells: BTreeMap<u32, Cell>,
    changed: bool,
}

/// First row, first column, last row, last column.
type Joined = [u32; 4];

/// A worksheet: its cells by row and column, its joined cells, and the rest as written.
struct Sheet {
    name: String,
    part: String,
    /// The part up to its cells and after them.
    before: String,
    after: String,
    rows: BTreeMap<u32, Row>,
    merges: Vec<Joined>,
    changed: bool,
    /// The width (in digits) the numbers put in a column need.
    wide: BTreeMap<u32, f64>,
}

/// The workbook a form is.
struct Book {
    sheets: Vec<Sheet>,
    shared: Vec<String>,
    kinds: Vec<crate::attach::CellKind>,
    /// The cell formats (`xf`), with the ones made here after `own_formats`.
    formats: Vec<String>,
    own_formats: usize,
    /// A format and the one like it that breaks lines.
    breaking: HashMap<usize, usize>,
    /// Each format's number format code (`None`: one of Excel's own that depends on where
    /// it is), the codes made here with their ids, and the formats made with them.
    codes: Vec<Option<String>>,
    new_codes: Vec<(u32, String)>,
    showing: HashMap<(usize, String), usize>,
    /// The first number format id the workbook has not taken.
    first_code: u32,
    /// Days are counted from 1904 (workbooks from a Mac).
    from_1904: bool,
    /// Defined names of the whole workbook and their formulas.
    names: HashMap<String, String>,
    /// A cell that named a shared string holds its own words now.
    from_shared: bool,
    results: Results,
    /// Whether a formula's result can differ from the one kept in the file.
    reached: HashMap<(usize, u32, u32), bool>,
    /// Cells read while working formulas out.
    reads: usize,
    depth: usize,
}

static SHEET_DATA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<sheetData\b[^>]*?(?:/>|>(.*?)</sheetData>)").unwrap());
static ROW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<row\b([^>]*?)(?:/>|>(.*?)</row>)").unwrap());
static CELL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<c\b([^>]*?)(?:/>|>(.*?)</c>)").unwrap());
static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<t\b[^>]*?(?:/>|>(.*?)</t>)").unwrap());
pub(crate) static PHONETIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<rPh\b.*?</rPh>").unwrap());
static FORMULA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<f\b([^>]*?)(?:/>|>(.*?)</f>)").unwrap());
static RESULT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<v\b[^>]*?(?:/>|>(.*?)</v>)").unwrap());
static MERGES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<mergeCells\b[^>]*?(?:/>|>.*?</mergeCells>)").unwrap());

static FORMATS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<cellXfs\b([^>]*)>(.*?)</cellXfs>").unwrap());
static XF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<xf\b(?:[^>]*/>|.*?</xf>)").unwrap());

/// The workbook's shared strings, in order.
fn shared_strings(xml: &str) -> Vec<String> {
    static SI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<si\b[^>]*?(?:/>|>(.*?)</si>)").unwrap());
    SI.captures_iter(xml)
        .map(|c| c.get(1).map_or(String::new(), |m| string_words(m.as_str())))
        .collect()
}

/// The words of a string item (`<si>`, `<is>`): its text runs, not its reading guide.
pub(crate) fn string_words(xml: &str) -> String {
    let xml = PHONETIC.replace_all(xml, "");
    WORDS
        .captures_iter(&xml)
        .filter_map(|c| c.get(1))
        .map(|m| unescape(m.as_str()))
        .collect()
}

/// A tag's attributes without `name="…"`.
fn without_attr(attrs: &str, name: &str) -> String {
    let mut out = attrs.to_string();
    let pattern = format!("{name}=\"");
    let mut from = 0;
    while let Some(i) = out[from..].find(&pattern).map(|i| i + from) {
        if !out[..i].ends_with(char::is_whitespace) {
            from = i + pattern.len();
            continue;
        }
        let Some(len) = out[i + pattern.len()..].find('"') else {
            break;
        };
        let space = out[..i].len() - out[..i].trim_end().len();
        out.replace_range(i - space..i + pattern.len() + len + 1, "");
        from = i - space;
    }
    out
}

fn with_r(attrs: &str, r: &str) -> String {
    format!(" r=\"{r}\"{}", without_attr(attrs, "r"))
}

/// A tag with the value of one attribute given by `f`, if it has it.
fn edit_attr(tag: &str, name: &str, f: impl FnOnce(&str) -> String) -> String {
    let Some(value) = attr(tag, name) else {
        return tag.to_string();
    };
    // `attr` gives a part of `tag` itself.
    let at = value.as_ptr() as usize - tag.as_ptr() as usize;
    format!("{}{}{}", &tag[..at], f(value), &tag[at + value.len()..])
}

/// `A3:D6`, with or without its `$`.
fn area_of(text: &str) -> Option<Joined> {
    let text = text.replace('$', "");
    let (a, b) = text.split_once(':').unwrap_or((&text, &text));
    let ((c0, r0), (c1, r1)) = (cell_ref(a)?, cell_ref(b)?);
    Some([r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)])
}

fn area_text(m: &Joined) -> String {
    let first = format!("{}{}", col_name(m[1]), m[0]);
    if m[0] == m[2] && m[1] == m[3] {
        first
    } else {
        format!("{first}:{}{}", col_name(m[3]), m[2])
    }
}

/// Which of a list's areas over the items' row go on to the last item.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spread {
    None,
    Ranges,
    All,
}

/// `sqref`, `ref`: areas parted by spaces, after rows were put in.
fn moved_areas(list: &str, rows: &Rows, spread: Spread) -> String {
    list.split_whitespace()
        .map(|a| {
            let Some(m) = area_of(a) else {
                return a.to_string();
            };
            let on = spread == Spread::All || (spread == Spread::Ranges && a.contains(':'));
            let (r0, r1) = if on {
                rows.span(m[0], m[2])
            } else {
                (rows.moved(m[0]), rows.moved(m[2]))
            };
            area_text(&[r0, m[1], r1.min(MAX_ROW), m[3]])
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Sheet {
    fn read(name: String, part: String, xml: &str) -> Option<Self> {
        let data = SHEET_DATA.captures(xml)?;
        let whole = data.get(0).expect("the whole match");
        let mut rows = BTreeMap::new();
        if let Some(data) = data.get(1) {
            let mut last_row = 0;
            for row in ROW.captures_iter(data.as_str()) {
                let attrs = row[1].to_string();
                let r = attr(&attrs, "r")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(last_row + 1);
                last_row = r;
                let mut cells = BTreeMap::new();
                let mut last_col = 0;
                if let Some(body) = row.get(2) {
                    for c in CELL.captures_iter(body.as_str()) {
                        let attrs = c[1].to_string();
                        let col = attr(&attrs, "r")
                            .and_then(cell_ref)
                            .map(|(col, _)| col)
                            .unwrap_or(last_col + 1);
                        last_col = col;
                        cells.insert(
                            col,
                            Cell {
                                attrs,
                                body: c.get(2).map_or("", |m| m.as_str()).to_string(),
                                changed: false,
                            },
                        );
                    }
                }
                rows.insert(
                    r,
                    Row {
                        attrs,
                        cells,
                        changed: false,
                    },
                );
            }
        }
        let after = xml[whole.end()..].to_string();
        static MERGE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"<mergeCell\b[^>]*>").unwrap());
        let merges = MERGES
            .find(&after)
            .map(|m| {
                MERGE
                    .find_iter(m.as_str())
                    .filter_map(|t| area_of(attr(t.as_str(), "ref")?))
                    .collect()
            })
            .unwrap_or_default();
        let mut sheet = Self {
            name,
            part,
            before: xml[..whole.start()].to_string(),
            after,
            rows,
            merges,
            changed: false,
            wide: BTreeMap::new(),
        };
        sheet.unshare_formulas();
        Some(sheet)
    }

    /// A formula shared by a column is kept once, in its first cell, and the others count
    /// from there: each gets its own, so rows can be put in between them.
    fn unshare_formulas(&mut self) {
        let mut first: HashMap<String, (u32, u32, String)> = HashMap::new();
        for (r, row) in &mut self.rows {
            for (col, cell) in &mut row.cells {
                let Some(f) = FORMULA.captures(&cell.body) else {
                    continue;
                };
                if attr(&f[1], "t") != Some("shared") {
                    continue;
                }
                let Some(si) = attr(&f[1], "si").map(str::to_string) else {
                    continue;
                };
                let own = f.get(2).map_or("", |m| m.as_str()).trim().to_string();
                let text = if own.is_empty() {
                    let Some((r0, c0, text)) = first.get(&si) else {
                        continue;
                    };
                    let (down, right) = (
                        i64::from(*r) - i64::from(*r0),
                        i64::from(*col) - i64::from(*c0),
                    );
                    escaped(&shared_from(&unescape(text), down, right))
                } else {
                    first.insert(si, (*r, *col, own.clone()));
                    own
                };
                let at = f.get(0).expect("the whole match").range();
                cell.body.replace_range(at, &format!("<f>{text}</f>"));
            }
        }
    }

    fn cell(&self, r: u32, col: u32) -> Option<&Cell> {
        self.rows.get(&r)?.cells.get(&col)
    }

    /// The joined cell at a place, if it is in one.
    fn joined(&self, r: u32, col: u32) -> Option<&Joined> {
        self.merges
            .iter()
            .find(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&col))
    }

    /// The `width` cells that show on a row from `col` on: (first column, last column).
    /// `None` when one of them is joined to a row above or below.
    fn shown(&self, r: u32, col: u32, width: u32) -> Option<Vec<(u32, u32)>> {
        let mut out = Vec::new();
        let mut c = col;
        for _ in 0..width {
            let cell = match self.joined(r, c) {
                None => (c, c),
                Some(m) if m[0] == r && m[2] == r && m[1] == c => (c, m[3]),
                Some(_) => return None,
            };
            if cell.1 > MAX_COL {
                return None;
            }
            out.push(cell);
            c = cell.1 + 1;
        }
        Some(out)
    }

    /// Joins a row's cells as `pattern` has them.
    fn join(&mut self, r: u32, pattern: impl Iterator<Item = (u32, u32)>) {
        for (c0, c1) in pattern {
            let m = [r, c0, r, c1];
            let crosses = |o: &Joined| o[0] <= r && o[2] >= r && o[1] <= c1 && o[3] >= c0;
            if c1 > c0 && !self.merges.iter().any(crosses) {
                self.merges.push(m);
            }
        }
    }

    /// The sheet with its cells written back (and the range it uses), the rest as it was.
    fn write(&self) -> String {
        let mut data = String::from("<sheetData>");
        let (mut lo_r, mut hi_r, mut lo_c, mut hi_c) = (u32::MAX, 0, u32::MAX, 0);
        for (r, row) in &self.rows {
            let attrs = if row.changed {
                without_attr(&row.attrs, "spans")
            } else {
                row.attrs.clone()
            };
            let attrs = with_r(&attrs, &r.to_string());
            if row.cells.is_empty() {
                data.push_str(&format!("<row{attrs}/>"));
                continue;
            }
            data.push_str(&format!("<row{attrs}>"));
            for (col, cell) in &row.cells {
                (lo_r, hi_r, lo_c, hi_c) =
                    (lo_r.min(*r), hi_r.max(*r), lo_c.min(*col), hi_c.max(*col));
                let attrs = with_r(&cell.attrs, &format!("{}{r}", col_name(*col)));
                if cell.body.is_empty() {
                    data.push_str(&format!("<c{attrs}/>"));
                } else {
                    data.push_str(&format!("<c{attrs}>{}</c>", cell.body));
                }
            }
            data.push_str("</row>");
        }
        data.push_str("</sheetData>");
        let joined = if self.merges.is_empty() {
            String::new()
        } else {
            let cells: String = self
                .merges
                .iter()
                .map(|m| format!("<mergeCell ref=\"{}\"/>", area_text(m)))
                .collect();
            format!(
                "<mergeCells count=\"{}\">{cells}</mergeCells>",
                self.merges.len()
            )
        };
        let after = MERGES.replace(&self.after, regex::NoExpand(&joined));
        let before = if hi_r == 0 {
            self.before.clone()
        } else {
            static DIMENSION: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r#"<dimension\b[^>]*/>"#).unwrap());
            let range = format!("{}{lo_r}:{}{hi_r}", col_name(lo_c), col_name(hi_c));
            DIMENSION
                .replace(&self.before, format!("<dimension ref=\"{range}\"/>"))
                .into_owned()
        };
        format!("{}{data}{after}", widened(&before, &self.wide))
    }
}

/// The part of a sheet before its cells with its columns as wide as `wide` says, those the
/// form gives no width of its own. Excel does it for a number typed in, which shows as
/// `####` where it does not fit.
fn widened(before: &str, wide: &BTreeMap<u32, f64>) -> String {
    static COLS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<cols\b[^>]*>(.*?)</cols>").unwrap());
    static COL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<col\b([^>]*?)/?>").unwrap());
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| tags("sheetFormatPr"));
    if wide.is_empty() {
        return before.to_string();
    }
    let usual: f64 = FORMAT
        .find(before)
        .and_then(|t| attr(t.as_str(), "defaultColWidth")?.parse().ok())
        .unwrap_or(8.43);
    let had = COLS.captures(before);
    // First column, last column, the other attributes.
    let mut cols: Vec<(u32, u32, String)> = had
        .iter()
        .flat_map(|c| COL.captures_iter(c.get(1).map_or("", |m| m.as_str())))
        .filter_map(|c| {
            let edge = |name| attr(&c[1], name)?.parse::<u32>().ok();
            let rest = without_attr(&without_attr(&c[1], "min"), "max");
            Some((edge("min")?, edge("max")?, rest))
        })
        .collect();
    let mut changed = false;
    for (&c, &need) in wide {
        let at = cols.iter().position(|(a, b, _)| (*a..=*b).contains(&c));
        let had = at.map(|i| cols.remove(i));
        let own = had
            .as_ref()
            .is_some_and(|(_, _, t)| matches!(attr(t, "customWidth"), Some("1" | "true")));
        let now = had
            .as_ref()
            .and_then(|(_, _, t)| attr(t, "width")?.parse().ok())
            .unwrap_or(usual);
        if own || now >= need {
            cols.extend(had);
            continue;
        }
        changed = true;
        let (a, b, rest) = had.unwrap_or((c, c, String::new()));
        if a < c {
            cols.push((a, c - 1, rest.clone()));
        }
        if b > c {
            cols.push((c + 1, b, rest.clone()));
        }
        let rest = without_attr(&without_attr(&rest, "width"), "customWidth");
        cols.push((c, c, format!("{rest} width=\"{need}\" customWidth=\"1\"")));
    }
    if !changed {
        return before.to_string();
    }
    cols.sort_by_key(|c| c.0);
    let all: String = cols
        .iter()
        .map(|(a, b, rest)| format!("<col min=\"{a}\" max=\"{b}\"{rest}/>"))
        .collect();
    let all = format!("<cols>{all}</cols>");
    match had {
        Some(_) => COLS.replace(before, regex::NoExpand(&all)).into_owned(),
        None => format!("{before}{all}"),
    }
}

/// Whether a cell's XML has a formula (`<f>`, not a font's `<family>`).
fn has_formula(body: &str) -> bool {
    body.contains("<f>") || body.contains("<f ") || body.contains("<f/>")
}

/// A cell of a repeated row copied to row `to`: a formula's references to its own row
/// moved with it (`=C5*D5` in row 6 is `=C6*D6`; the row above's too in the columns
/// `chained`), its last result left out. `None` for a formula that holds no text of its
/// own. `series`: the form's own rows go on as Excel fills them down, every reference a row
/// on (`=단가!B2`, `=단가!B3`; `goes_on`).
fn moved_cell(
    cell: &Cell,
    from: u32,
    to: u32,
    chained: &dyn Fn(u32) -> bool,
    series: bool,
) -> Option<Cell> {
    let Some(f) = FORMULA.captures(&cell.body) else {
        return Some(Cell {
            changed: true,
            ..cell.clone()
        });
    };
    let text = f.get(2).map_or("", |m| m.as_str());
    if text.trim().is_empty() {
        return None;
    }
    // An array's formula goes on as one, on its new row: as a plain one (Excel 365 writes
    // `=SUM(B3:C3*B$2:C$2)` as an array) it gave `#VALUE!` (12-22, F5).
    let array = match (attr(&f[1], "t"), attr(&f[1], "ref").and_then(area_of)) {
        (Some("array"), Some(a)) if a[0] == from && a[2] == from => {
            format!(" t=\"array\" ref=\"{}\"", area_text(&[to, a[1], to, a[3]]))
        }
        (Some("array" | "dataTable"), _) => return None,
        _ => String::new(),
    };
    let text = unescape(text);
    let text = escaped(&if series {
        shared_from(&text, i64::from(to) - i64::from(from), 0)
    } else {
        moved_refs(&text, from, to, chained)
    });
    Some(Cell {
        attrs: without_attr(&cell.attrs, "t"),
        body: format!("<f{array}>{text}</f>"),
        changed: true,
    })
}

/// `cell` in the look of `own`, a cell that was there.
fn in_look_of(mut cell: Cell, own: Option<&Cell>) -> Cell {
    if let Some(style) = own.and_then(|c| attr(&c.attrs, "s")) {
        cell.attrs = format!(" s=\"{style}\"{}", without_attr(&cell.attrs, "s"));
    }
    cell
}

/// How the formulas of a form's rows go on from the first one's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoesOn {
    /// As the items' row does: references to its own row move (`moved_refs`).
    Own,
    /// As Excel fills down: every reference moves (`shared_from`).
    Series,
}

/// How formula `a` of row `from` goes on over the formulas `below` it, each with its row:
/// one way for all of them. `None` where they are formulas of their own. Taken row by row,
/// `=단가!B2`, `=단가!B3` was let go on, and then written as `=단가!B2` twice: every line had
/// the first one's price (12-23, x1).
fn goes_on(
    a: &str,
    from: u32,
    below: &[(u32, String)],
    chained: &dyn Fn(u32) -> bool,
) -> Option<GoesOn> {
    let bare = |f: &str| f.replace(' ', "");
    let all = |f: &dyn Fn(u32) -> String| below.iter().all(|(r, b)| bare(&f(*r)) == bare(b));
    if all(&|r| moved_refs(a, from, r, chained)) {
        Some(GoesOn::Own)
    } else if all(&|r| shared_from(a, i64::from(r) - i64::from(from), 0)) {
        Some(GoesOn::Series)
    } else {
        None
    }
}

/// The formulas of a column on those of `rows` that have one.
fn formulas_below(
    sheet: &Sheet,
    col: u32,
    rows: std::ops::RangeInclusive<u32>,
) -> Vec<(u32, String)> {
    rows.filter_map(|r| Some((r, formula_of(sheet.cell(r, col)?)?.0)))
        .collect()
}

/// The cells of a sheet whose formulas are a list over rows: the next cell's is the same
/// one row on (`=견적!A3`, `=견적!A4` …).
fn listed(sheet: &Sheet) -> HashSet<(u32, u32)> {
    let formulas: HashMap<(u32, u32), String> = sheet
        .rows
        .iter()
        .flat_map(|(r, row)| {
            row.cells
                .iter()
                .filter_map(move |(c, cell)| Some(((*r, *c), formula_of(cell)?.0)))
        })
        .collect();
    let mut out = HashSet::new();
    for (&(r, c), f) in &formulas {
        for next in [(r + 1, c), (r, c + 1)] {
            if formulas
                .get(&next)
                .is_some_and(|g| g != f && *g == shared_from(f, 1, 0))
            {
                out.extend([(r, c), next]);
            }
        }
    }
    out
}

/// The code of an `<xf>`'s format where it is one of Excel's own for plain numbers that the
/// file does not spell out (37-41 and 43; 42 and 44 have the country's currency).
fn own_number_code(xf: &str) -> Option<&'static str> {
    Some(match attr(xf, "numFmtId")? {
        "37" => "#,##0;-#,##0",
        "38" => "#,##0;[Red]-#,##0",
        "39" => "#,##0.00;-#,##0.00",
        "40" => "#,##0.00;[Red]-#,##0.00",
        "41" => "_-* #,##0_-;-* #,##0_-;_-* \"-\"_-;_-@_-",
        "43" => "_-* #,##0.00_-;-* #,##0.00_-;_-* \"-\"??_-;_-@_-",
        _ => return None,
    })
}

/// Number format `code` with `unit` before or after the digits of each of its sections (a
/// number above zero, below it, zero).
///
/// A section's number is all its digit places, from the first one on, whatever words stand
/// before it: `"△"#,##0` took a `₩` between its `##` and its `0`, and a loss read
/// `△1,23₩4` (12-24, B1).
fn with_unit(code: &str, unit: &str, before: bool) -> String {
    /// One section as far as it is read.
    #[derive(Default)]
    struct Section {
        /// Where its digit places start and end.
        digits: Option<(usize, usize)>,
        /// It shows a digit whatever the number (`0`), not only the ones there are (`#`).
        zero: bool,
        words: bool,
    }
    let mut sections = vec![Section::default()];
    let mut chars = code.char_indices();
    while let Some((i, c)) = chars.next() {
        let Some(now) = sections.last_mut() else {
            break;
        };
        match c {
            ';' => sections.push(Section::default()),
            '"' => {
                chars.by_ref().find(|(_, d)| *d == '"');
                now.words = true;
            }
            '[' => {
                chars.by_ref().find(|(_, d)| *d == ']');
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '0' | '#' => {
                now.zero |= c == '0';
                now.digits = Some((now.digits.map_or(i, |d| d.0), i + 1));
            }
            // A place that only keeps room (`"-"??`) starts no number.
            '?' => now.digits = now.digits.map(|(a, _)| (a, i + 1)),
            _ => {}
        }
    }
    let mut out = code.to_string();
    for s in sections.iter().rev() {
        // Words in place of a number (`"없음"#`) are left as they are.
        if let Some((a, b)) = s.digits
            && (s.zero || !s.words)
        {
            out.insert_str(if before { a } else { b }, &format!("\"{unit}\""));
        }
    }
    out
}

/// The header words of a column that counts its rows.
fn counts_rows(head: &str) -> bool {
    let head = head.trim().trim_end_matches('.').to_lowercase();
    matches!(
        head.as_str(),
        "no" | "번호" | "순번" | "연번" | "#" | "№" | "nr" | "n°"
    )
}

/// The formula in a cell, as written in Excel, and whether it is a plain one (not an
/// array's or a data table's).
fn formula_of(cell: &Cell) -> Option<(String, bool)> {
    let f = FORMULA.captures(&cell.body)?;
    let text = unescape(f.get(2).map_or("", |m| m.as_str()));
    let plain = attr(&f[1], "t").is_none_or(|t| t == "normal") && !text.trim().is_empty();
    Some((text, plain))
}

/// A formula inside XML, without the characters XML cannot hold (one from a value put in
/// its words, and the file did not open; 12-22, V9).
fn escaped(formula: &str) -> String {
    let held = |c: &char| match c {
        '\t' | '\n' | '\r' => true,
        '\u{FFFE}' | '\u{FFFF}' => false,
        c => *c as u32 >= 0x20,
    };
    formula
        .chars()
        .filter(held)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A tag's name and attributes, with quoted `>` in them.
fn tags(names: &str) -> Regex {
    Regex::new(&format!(
        r#"<(?:\w+:)?(?:{names})\b(?:[^>"']|"[^"]*"|'[^']*')*>"#
    ))
    .unwrap()
}

fn replace_tags(xml: &str, tags: &Regex, f: impl Fn(&str) -> String) -> String {
    tags.replace_all(xml, |c: &regex::Captures<'_>| f(&c[0]))
        .into_owned()
}

/// What a sheet has around its cells, after rows were put into the sheet `name` (`own`:
/// this one): rules, filters, links, frozen rows, page breaks, and formulas anywhere.
fn moved_extras(xml: &str, own: bool, name: &str, rows: &Rows) -> String {
    static SQREF: LazyLock<Regex> =
        LazyLock::new(|| tags("conditionalFormatting|dataValidation|protectedRange|ignoredError"));
    static FILTER: LazyLock<Regex> = LazyLock::new(|| tags("autoFilter|sortState|sortCondition"));
    static LINK: LazyLock<Regex> = LazyLock::new(|| tags("hyperlink"));
    static PANE: LazyLock<Regex> = LazyLock::new(|| tags("pane"));
    static BREAKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<rowBreaks\b.*?</rowBreaks>").unwrap());
    static BREAK: LazyLock<Regex> = LazyLock::new(|| tags("brk"));
    static FORMULAS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(<(?:\w+:)?(?:formula[12]?|f)(?:\s[^>]*)?>)([^<]*)(</)").unwrap()
    });
    static AREAS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<(?:\w+:)?sqref>)([^<]*)(</)").unwrap());
    let reach = if own { Reach::Fixed } else { Reach::All };
    let out = FORMULAS.replace_all(xml, |c: &regex::Captures<'_>| {
        let f = grown(&unescape(&c[2]), own, name, rows, reach);
        format!("{}{}{}", &c[1], escaped(&f), &c[3])
    });
    if !own {
        return out.into_owned();
    }
    let area =
        |tag: &str, name: &str, spread| edit_attr(tag, name, |v| moved_areas(v, rows, spread));
    let out = AREAS.replace_all(&out, |c: &regex::Captures<'_>| {
        format!(
            "{}{}{}",
            &c[1],
            moved_areas(&c[2], rows, Spread::All),
            &c[3]
        )
    });
    let out = replace_tags(&out, &SQREF, |t| area(t, "sqref", Spread::All));
    let out = replace_tags(&out, &FILTER, |t| area(t, "ref", Spread::Ranges));
    let out = replace_tags(&out, &LINK, |t| area(t, "ref", Spread::None));
    let out = replace_tags(&out, &PANE, |t| {
        let split: Option<u32> = attr(t, "ySplit").and_then(|v| v.parse().ok());
        match (attr(t, "state"), split) {
            (Some("frozen" | "frozenSplit"), Some(split)) if rows.at <= split => {
                let t = edit_attr(t, "ySplit", |_| (split + rows.count).to_string());
                area(&t, "topLeftCell", Spread::None)
            }
            _ => t.to_string(),
        }
    });
    BREAKS
        .replace_all(&out, |c: &regex::Captures<'_>| {
            replace_tags(&c[0], &BREAK, |t| {
                edit_attr(t, "id", |v| match v.parse::<u32>() {
                    // After the items' row: after the last of them.
                    Ok(id) if id == rows.row => rows.last.to_string(),
                    Ok(id) => rows.moved(id).to_string(),
                    Err(_) => v.to_string(),
                })
            })
        })
        .into_owned()
}

/// Pictures, text boxes, charts on a sheet: where they start and end moves with its rows.
fn moved_drawing(xml: &str, rows: &Rows) -> String {
    static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)<(?:\w+:)?(?:twoCellAnchor|oneCellAnchor)\b.*?</(?:\w+:)?(?:twoCellAnchor|oneCellAnchor)>",
        )
        .unwrap()
    });
    static EDGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<(?:\w+:)?row>)\s*(\d+)\s*(</)").unwrap());
    ANCHOR
        .replace_all(xml, |c: &regex::Captures<'_>| {
            let anchor = &c[0];
            let open = &anchor[..anchor.find('>').map_or(anchor.len(), |i| i + 1)];
            let how = attr(open, "editAs");
            if how == Some("absolute") {
                return anchor.to_string();
            }
            // Counted from 0. The first is where it starts, the second where it ends.
            let mut start = None;
            EDGE.replacen(anchor, 2, |c: &regex::Captures<'_>| {
                let row: u32 = c[2].parse().unwrap_or(0);
                let moved = match start {
                    // Moved but not stretched.
                    Some(by) if how == Some("oneCell") => row + by,
                    _ => rows.moved(row.saturating_add(1)) - 1,
                };
                start.get_or_insert(moved - row);
                format!("{}{moved}{}", &c[1], &c[3])
            })
            .into_owned()
        })
        .into_owned()
}

/// The boxes of notes.
fn moved_boxes(xml: &str, rows: &Rows) -> String {
    static ROW_OF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<x:Row>)\s*(\d+)\s*(</)").unwrap());
    static BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(<x:Anchor>)([^<]*)(</)").unwrap());
    let out = ROW_OF.replace_all(xml, |c: &regex::Captures<'_>| {
        let row: u32 = c[2].parse().unwrap_or(0);
        format!(
            "{}{}{}",
            &c[1],
            rows.moved(row.saturating_add(1)) - 1,
            &c[3]
        )
    });
    BOX.replace_all(&out, |c: &regex::Captures<'_>| {
        let mut n: Vec<String> = c[2].split(',').map(|s| s.trim().to_string()).collect();
        // Left column and offset, top row and offset, right column and offset, bottom row
        // and offset.
        if let [_, _, top, _, _, _, bottom, _] = n.as_mut_slice()
            && let (Ok(a), Ok(b)) = (top.parse::<u32>(), bottom.parse::<u32>())
        {
            let by = rows.moved(a.saturating_add(1)) - 1 - a;
            (*top, *bottom) = ((a + by).to_string(), (b + by).to_string());
        }
        format!("{}{}{}", &c[1], n.join(", "), &c[3])
    })
    .into_owned()
}

/// The parts a part names in its `.rels`: (the kind's last word, the part's name).
fn related(parts: &[Part], part: &str) -> Vec<(String, String)> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let Some(rels) = text_of(parts, &format!("{dir}/_rels/{file}.rels")) else {
        return Vec::new();
    };
    static REL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<Relationship\b[^>]*>").unwrap());
    REL.find_iter(&rels)
        .filter_map(|t| {
            let t = t.as_str();
            let kind = attr(t, "Type")?.rsplit('/').next()?.to_string();
            Some((kind, resolved(dir, &unescape(attr(t, "Target")?))))
        })
        .collect()
}

/// `../drawings/drawing1.xml` from `xl/worksheets`.
fn resolved(dir: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_string();
    }
    let mut out: Vec<&str> = dir.split('/').filter(|d| !d.is_empty()).collect();
    for step in target.split('/') {
        match step {
            ".." => {
                out.pop();
            }
            "." | "" => {}
            _ => out.push(step),
        }
    }
    out.join("/")
}

/// The sheets a workbook lists: (name, part).
fn sheet_list(parts: &[Part]) -> Vec<(String, String)> {
    static SHEET: LazyLock<Regex> = LazyLock::new(|| tags("sheet"));
    let Some(book) = text_of(parts, "xl/workbook.xml") else {
        return Vec::new();
    };
    static REL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<Relationship\b[^>]*>").unwrap());
    let rels = text_of(parts, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let targets: HashMap<String, String> = REL
        .find_iter(&rels)
        .filter_map(|t| {
            let t = t.as_str();
            let target = resolved("xl", &unescape(attr(t, "Target")?));
            Some((attr(t, "Id")?.to_string(), target))
        })
        .collect();
    SHEET
        .find_iter(&book)
        .filter_map(|t| {
            let t = t.as_str();
            let name = unescape(attr(t, "name")?);
            // `attr` finds `r:id` by `id`, and `sheetId` is not one.
            let part = targets.get(attr(t, "id")?)?.clone();
            Some((name, part))
        })
        .collect()
}

/// The name of the one place that is all a cell holds.
fn only_place(words: &str) -> Option<String> {
    match places(words).as_slice() {
        [(a, b, name)] if words.trim() == &words[*a..*b] && mark(name).is_none() => {
            Some(name.clone())
        }
        _ => None,
    }
}

/// Whether a cell with places has words of its own around them.
fn has_own_words(words: &str) -> bool {
    let mut at = 0;
    let mut own = String::new();
    for (a, b, _) in places(words) {
        own.push_str(&words[at..a]);
        at = b;
    }
    own.push_str(&words[at..]);
    !own.trim().is_empty()
}

impl Book {
    fn read(parts: &[Part]) -> Self {
        let listed = sheet_list(parts);
        let sheets = parts
            .iter()
            .filter(|p| p.name.starts_with("xl/worksheets/") && p.name.ends_with(".xml"))
            .filter_map(|p| {
                let name = listed
                    .iter()
                    .find(|(_, part)| *part == p.name)
                    .map(|(n, _)| n.clone())
                    .unwrap_or_default();
                Sheet::read(name, p.name.clone(), &String::from_utf8_lossy(&p.bytes))
            })
            .collect();
        let book = text_of(parts, "xl/workbook.xml").unwrap_or_default();
        let formats: Vec<String> = text_of(parts, "xl/styles.xml")
            .and_then(|x| {
                let all = FORMATS.captures(&x)?;
                Some(
                    XF.find_iter(&all[2])
                        .map(|m| m.as_str().to_string())
                        .collect(),
                )
            })
            .unwrap_or_default();
        Self {
            sheets,
            own_formats: formats.len(),
            formats,
            breaking: HashMap::new(),
            codes: text_of(parts, "xl/styles.xml")
                .map(|x| crate::attach::style_codes(&x))
                .unwrap_or_default(),
            new_codes: Vec::new(),
            showing: HashMap::new(),
            first_code: text_of(parts, "xl/styles.xml")
                .map_or(164, |x| crate::attach::free_format_id(&x)),
            shared: text_of(parts, "xl/sharedStrings.xml")
                .map(|x| shared_strings(&x))
                .unwrap_or_default(),
            kinds: text_of(parts, "xl/styles.xml")
                .map(|x| crate::attach::style_kinds(&x))
                .unwrap_or_default(),
            from_1904: book.contains("date1904=\"1\"") || book.contains("date1904=\"true\""),
            names: HashMap::new(),
            from_shared: false,
            results: Results::new(),
            reached: HashMap::new(),
            reads: 0,
            depth: 0,
        }
    }

    /// A cell's words, when it holds words (not a number or a formula).
    fn words(&self, cell: &Cell) -> Option<String> {
        if has_formula(&cell.body) {
            return None;
        }
        match attr(&cell.attrs, "t") {
            Some("s") => {
                let v = RESULT.captures(&cell.body)?;
                let i: usize = v.get(1)?.as_str().trim().parse().ok()?;
                self.shared.get(i).cloned()
            }
            Some("inlineStr") => Some(string_words(&cell.body)),
            _ => None,
        }
    }

    /// Whether a cell holds anything: a value, words or a formula.
    fn filled(&self, cell: &Cell) -> bool {
        if has_formula(&cell.body) {
            return true;
        }
        match self.words(cell) {
            Some(w) => !w.is_empty(),
            None => cell.body.contains("<v>") || cell.body.contains("<v "),
        }
    }

    fn style(cell: &Cell) -> Option<String> {
        attr(&cell.attrs, "s").map(str::to_string)
    }

    /// The whole number a cell holds by itself.
    fn whole(&self, cell: &Cell) -> Option<f64> {
        if has_formula(&cell.body) || !matches!(attr(&cell.attrs, "t"), None | Some("n")) {
            return None;
        }
        let v = RESULT.captures(&cell.body)?.get(1)?.as_str();
        let v: f64 = v.trim().parse().ok()?;
        (v >= 0.0 && v.fract() == 0.0 && v < 1e9).then_some(v)
    }

    /// The columns of the items' row `t` that count the rows, and the number they start
    /// at: the next row has the next one, or the column's header says it does.
    fn counted(&self, i: usize, t: u32) -> Vec<(u32, f64)> {
        let sheet = &self.sheets[i];
        let Some(row) = sheet.rows.get(&t) else {
            return Vec::new();
        };
        let headed = |col: u32| {
            (1..t)
                .rev()
                .take(3)
                .find_map(|r| self.words(sheet.cell(r, col)?))
                .is_some_and(|w| counts_rows(&w))
        };
        row.cells
            .iter()
            .filter_map(|(col, c)| Some((*col, self.whole(c)?)))
            .filter(|(col, v)| {
                let next = sheet.cell(t + 1, *col).and_then(|c| self.whole(c));
                next == Some(v + 1.0) || (next.is_none() && *v == 1.0 && headed(*col))
            })
            .collect()
    }

    /// A format like `style` that shows a number in `code`.
    fn showing(&mut self, style: Option<String>, code: String) -> Option<String> {
        let id: usize = style.as_deref().unwrap_or("0").parse().ok()?;
        let Some(xf) = self.formats.get(id) else {
            return style;
        };
        let key = (id, code);
        if let Some(new) = self.showing.get(&key) {
            return Some(new.to_string());
        }
        let end = xf.find('>')?;
        let close = if xf[..end].ends_with('/') { "/" } else { "" };
        let open = xf[..end].trim_end_matches('/');
        let open = without_attr(&without_attr(open, "numFmtId"), "applyNumberFormat");
        let rest = xf[end..].to_string();
        let format = match self.new_codes.iter().find(|(_, c)| *c == key.1) {
            Some((id, _)) => *id,
            None => {
                let next = self
                    .new_codes
                    .last()
                    .map_or(self.first_code, |(id, _)| id + 1);
                self.new_codes.push((next, key.1.clone()));
                next
            }
        };
        let new = self.formats.len();
        self.formats.push(format!(
            "{} numFmtId=\"{format}\" applyNumberFormat=\"1\"{close}{rest}",
            open.trim_end()
        ));
        self.like(id, new, Some(key.1.clone()));
        self.showing.insert(key, new);
        Some(new.to_string())
    }

    /// What is known of format `id` goes for the new one `new` too, its code aside.
    fn like(&mut self, id: usize, new: usize, code: Option<String>) {
        let kind = self.kinds.get(id).copied().unwrap_or_default();
        self.kinds.resize(new, Default::default());
        self.kinds.push(kind);
        self.codes.resize(new, None);
        self.codes.push(code);
    }

    /// The style in which a cell of `style` shows a number as it is written, and `None` for
    /// one it would show as another (`$1,200` in a cell of 원): that one stays words.
    /// `said`: the form itself has words in the cell (`{{합계}}원`).
    fn shown_as(
        &mut self,
        style: Option<String>,
        number: &crate::filegen::Written<'_>,
        said: bool,
    ) -> Option<Option<String>> {
        let id: usize = style.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0);
        let unit = number.prefix.or(number.suffix);
        let code = match self.codes.get(id) {
            // A format of Excel's own that depends on the country. Those of plain numbers
            // take a unit as any other does: `{{합계}}원` lost its 원 in them (12-23, x2).
            Some(None) => match self.formats.get(id).and_then(|xf| own_number_code(xf)) {
                Some(code) if unit.is_some() => code.to_string(),
                _ => return Some(style),
            },
            Some(Some(code)) => code.clone(),
            None => "General".to_string(),
        };
        if code.eq_ignore_ascii_case("general") {
            return Some(match number.format() {
                Some(code) => self.showing(style, code),
                None => style,
            });
        }
        // `[$₩-412]` is ₩, `[$-412]` no currency.
        let marks = code.replace("[$", "[");
        let won = marks.contains(['₩', '원', '\u{FFE6}']) || marks.contains("KRW");
        let other = marks.contains(['$', '€', '£', '¥', '円', '元']);
        match unit {
            Some("$") if won => None,
            Some("₩" | "원") if other && !won => None,
            Some("$") if !other => Some(self.showing(style, with_unit(&code, "$", true))),
            Some("원") if said && !won => Some(self.showing(style, with_unit(&code, "원", false))),
            Some("₩") if said && !won => Some(self.showing(style, with_unit(&code, "₩", true))),
            _ => Some(style),
        }
    }

    /// A format like `style` whose words break into lines: Excel shows a line break in a
    /// cell only then, and ran the lines together.
    fn breaking(&mut self, style: Option<String>) -> Option<String> {
        let id: usize = style.as_deref().unwrap_or("0").parse().ok()?;
        let Some(xf) = self.formats.get(id) else {
            return style;
        };
        if xf.contains("wrapText=\"1\"") || xf.contains("wrapText=\"true\"") {
            return style;
        }
        if let Some(new) = self.breaking.get(&id) {
            return Some(new.to_string());
        }
        let end = xf.find('>')?;
        let open = xf[..end].trim_end_matches('/');
        let open = format!(
            "{} applyAlignment=\"1\"",
            without_attr(open, "applyAlignment")
        );
        let inside = xf[end + 1..].trim_end_matches("</xf>");
        let inside = match inside.find("<alignment") {
            Some(i) => {
                let to = i + inside[i..].find('>')?;
                let had = inside[i..to].trim_end_matches('/');
                let had = without_attr(&without_attr(had, "wrapText"), "shrinkToFit");
                let rest = &inside[to + 1..];
                let rest = rest.strip_prefix("</alignment>").unwrap_or(rest);
                format!("{}{had} wrapText=\"1\"/>{rest}", &inside[..i])
            }
            None => format!("<alignment wrapText=\"1\"/>{inside}"),
        };
        let new = self.formats.len();
        self.formats.push(format!("{open}>{inside}</xf>"));
        let code = self.codes.get(id).cloned().unwrap_or_default();
        self.like(id, new, code);
        self.breaking.insert(id, new);
        Some(new.to_string())
    }

    /// A cell at (row, col) holding `value`: a number where the cell's format shows one
    /// (a date in a date cell, a percent in a percent cell), else the words.
    fn put(
        &mut self,
        i: usize,
        at: (u32, u32),
        style: Option<String>,
        value: &str,
        row_attrs: &str,
    ) -> Result<(), String> {
        self.put_said(i, at, style, value, row_attrs, false)
    }

    /// `put`, for a value the form has words of its own around (`said`).
    fn put_said(
        &mut self,
        i: usize,
        (r, col): (u32, u32),
        mut style: Option<String>,
        value: &str,
        row_attrs: &str,
        said: bool,
    ) -> Result<(), String> {
        let kind = style
            .as_deref()
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|s| self.kinds.get(s).copied())
            .unwrap_or_default();
        let number = if kind.words {
            None
        } else if kind.date {
            // A date's days, as this workbook counts them.
            crate::filegen::xlsx_value(value)
                .filter(|(_, shape)| *shape == 12)
                .map(|(v, _)| if self.from_1904 { v - 1462.0 } else { v })
                .filter(|v| *v >= 0.0)
        } else {
            let number = crate::filegen::written_number(value.trim())
                .filter(|n| (n.suffix == Some("%")) == kind.percent);
            // As it is written: `1.10` turned to 1.1, `110234567890` to 1.1E+11, `$1,200`
            // to `1,200원`, and the 원 the form has after a place was gone (12-22, F9).
            number.and_then(|n| {
                if !kind.percent {
                    style = self.shown_as(style.clone(), &n, said)?;
                }
                Some(n.value)
            })
        };
        if number.is_some() && !value.is_empty() && self.sheets[i].joined(r, col).is_none() {
            let wide: u32 = value
                .trim()
                .chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum();
            let need = self.sheets[i].wide.entry(col).or_default();
            *need = need.max(f64::from(wide) + 1.5);
        }
        let lines = number.is_none() && value.contains('\n');
        let style = if lines { self.breaking(style) } else { style };
        let mut attrs = String::new();
        if let Some(s) = &style {
            attrs.push_str(&format!(" s=\"{s}\""));
        }
        let body = if value.is_empty() {
            String::new()
        } else if let Some(v) = number {
            format!("<v>{v}</v>")
        } else {
            let units = value.encode_utf16().count();
            if units > crate::filegen::CELL_UNITS {
                let cell = format!("{}{r}", col_name(col));
                return Err(format!(
                    "양식의 '{cell}' 칸에 넣을 글이 너무 깁니다 ({units}자, 엑셀 한 칸은 32,767자까지)"
                ));
            }
            attrs.push_str(" t=\"inlineStr\"");
            format!(
                "<is><t xml:space=\"preserve\">{}</t></is>",
                crate::filegen::xml(value)
            )
        };
        self.set(
            i,
            (r, col),
            row_attrs,
            Cell {
                attrs,
                body,
                changed: true,
            },
        );
        if lines && let Some(row) = self.sheets[i].rows.get_mut(&r) {
            // As high as its lines, unless the form sets a height.
            let fixed = matches!(attr(&row.attrs, "customHeight"), Some("1" | "true"));
            if !fixed {
                row.attrs = without_attr(&row.attrs, "ht");
            }
        }
        Ok(())
    }

    fn set(&mut self, i: usize, (r, col): (u32, u32), row_attrs: &str, cell: Cell) {
        let sheet = &mut self.sheets[i];
        let row = sheet.rows.entry(r).or_insert_with(|| Row {
            attrs: row_attrs.to_string(),
            cells: BTreeMap::new(),
            changed: true,
        });
        row.changed = true;
        row.cells.insert(col, cell);
        sheet.changed = true;
    }

    /// The words of a cell with their places filled in.
    fn said(words: &str, values: &Values, item: Option<(&J, &str)>, report: &mut Report) -> String {
        let mut text = String::new();
        let mut at = 0;
        for (a, b, name) in places(words) {
            text.push_str(&words[at..a]);
            if let Some(got) = resolve(&name, values, item.map(|i| i.0), item.map(|i| i.1), report)
            {
                text.push_str(&got.plain());
            }
            at = b;
        }
        text.push_str(&words[at..]);
        text
    }

    fn fill(
        &mut self,
        i: usize,
        values: &Values,
        report: &mut Report,
        parts: &mut [Part],
    ) -> Result<(), String> {
        let marked: Vec<u32> = self.sheets[i]
            .rows
            .iter()
            .filter(|(_, row)| {
                row.cells.values().any(|c| {
                    self.words(c).is_some_and(|w| {
                        places(&w)
                            .iter()
                            .any(|(_, _, n)| mark(n).is_some_and(|m| m.0))
                    })
                })
            })
            .map(|(r, _)| *r)
            .collect();
        for r in marked.into_iter().rev() {
            self.repeat(i, r, values, report, parts)?;
        }
        let (tables, mut spots): (Vec<(u32, u32)>, Vec<_>) = self.sheets[i]
            .rows
            .iter()
            .flat_map(|(r, row)| {
                row.cells
                    .iter()
                    .filter(|(_, c)| !c.changed && self.words(c).is_some_and(|w| w.contains("{{")))
                    .map(move |(col, _)| (*r, *col))
            })
            .partition(|(r, col)| {
                let words = self.words(&self.sheets[i].rows[r].cells[col]);
                let name = words.as_deref().and_then(only_place);
                name.and_then(|n| values.get(&n, None))
                    .is_some_and(|got| got.table().is_some())
            });
        // Tables last, from the lowest up: one that puts rows in moves only what is done.
        spots.extend(tables.into_iter().rev());
        for (r, col) in spots {
            let cell = self.sheets[i].rows[&r].cells[&col].clone();
            let row_attrs = self.sheets[i].rows[&r].attrs.clone();
            let words = self.words(&cell).unwrap_or_default();
            self.from_shared |= attr(&cell.attrs, "t") == Some("s");
            if let Some(name) = only_place(&words) {
                let Some(got) = resolve(&name, values, None, None, report) else {
                    continue;
                };
                if let Some(rows) = got.table() {
                    self.table(i, (r, col), &cell, &rows, &name, parts)?;
                } else {
                    self.put(i, (r, col), Self::style(&cell), &got.plain(), &row_attrs)?;
                }
                continue;
            }
            let text = Self::said(&words, values, None, report);
            self.put_said(i, (r, col), Self::style(&cell), &text, &row_attrs, true)?;
        }
        self.fill_in_formulas(i, values, report);
        Ok(())
    }

    /// Places in a formula's words: `="제목: {{번호}}"`.
    fn fill_in_formulas(&mut self, i: usize, values: &Values, report: &mut Report) {
        let sheet = &mut self.sheets[i];
        for row in sheet.rows.values_mut() {
            for cell in row.cells.values_mut() {
                if !cell.body.contains("{{") {
                    continue;
                }
                let Some((formula, _)) = formula_of(cell) else {
                    continue;
                };
                let mut out = String::new();
                for p in pieces(&formula) {
                    let raw = &formula[p.at.clone()];
                    match &p.tok {
                        crate::sheetcalc::Tok::Text(words) if words.contains("{{") => {
                            let said = Self::said(words, values, None, report);
                            out.push_str(&format!("\"{}\"", said.replace('"', "\"\"")));
                        }
                        _ => out.push_str(raw),
                    }
                }
                if out != formula {
                    cell.body = format!("<f>{}</f>", escaped(&out));
                    cell.changed = true;
                    sheet.changed = true;
                }
            }
        }
    }

    /// Whether an item can go on row `r` of the form, below the items' row `t`: nothing is
    /// on it but the same formulas, and its cells are joined as that row's (or not at all).
    fn row_is_free(&self, i: usize, t: u32, r: u32, counted: &[(u32, f64)]) -> bool {
        let sheet = &self.sheets[i];
        let chained = |c: u32| sheet.cell(t, c).is_some_and(|c| self.filled(c));
        let joined = sheet
            .merges
            .iter()
            .filter(|m| (m[0]..=m[2]).contains(&r))
            .all(|m| m[0] <= t || (m[0] == m[2] && sheet.merges.contains(&[t, m[1], t, m[3]])));
        joined
            && sheet.rows.get(&r).is_none_or(|row| {
                row.cells
                    .iter()
                    .filter(|(_, c)| self.filled(c))
                    .all(|(col, c)| {
                        // The rows' own numbers, written ahead.
                        if let Some((_, first)) = counted.iter().find(|n| n.0 == *col) {
                            return self.whole(c) == Some(first + f64::from(r - t));
                        }
                        let own = sheet.cell(t, *col).and_then(formula_of);
                        match (own, formula_of(c)) {
                            // With the rows above it: they go on one way (`goes_on`).
                            (Some((a, plain)), Some((b, too))) => {
                                plain == too && !b.trim().is_empty() && {
                                    let below = formulas_below(sheet, *col, t + 1..=r);
                                    goes_on(&a, t, &below, &chained).is_some()
                                }
                            }
                            _ => false,
                        }
                    })
            })
    }

    /// A row holding `{{#list}}`: one row per item from it downwards, over the rows the
    /// form left empty (formulas in them are kept) and as many put in as are still wanted.
    fn repeat(
        &mut self,
        i: usize,
        t: u32,
        values: &Values,
        report: &mut Report,
        parts: &mut [Part],
    ) -> Result<(), String> {
        let words: Vec<(u32, String)> = self.sheets[i].rows[&t]
            .cells
            .iter()
            .filter_map(|(col, c)| self.words(c).map(|w| (*col, w)))
            .collect();
        let all: String = words.iter().map(|(_, w)| w.as_str()).collect();
        let Some(list) = places(&all)
            .into_iter()
            .find_map(|(_, _, n)| mark(&n).filter(|m| m.0).map(|m| m.1.to_string()))
        else {
            return Ok(());
        };
        if !places(&all)
            .iter()
            .any(|(_, _, n)| mark(n) == Some((false, list.as_str())))
        {
            report.problem(stray(&list));
            return Ok(());
        }
        report.found += 1;
        let items = match values.get(&list, None) {
            Some(got) => got.items().unwrap_or_else(|| vec![J::Str(got.text())]),
            None => {
                report.unknown(&list);
                return Ok(());
            }
        };
        let tall = |m: &&Joined| {
            m[0] == t && m[2] > t && words.iter().any(|(c, w)| *c == m[1] && w.contains("{{"))
        };
        if items.len() > 1 && self.sheets[i].merges.iter().any(|m| tall(&m)) {
            let place = format!("{{{{#{list}}}}}");
            return Err(format!(
                "양식의 '{place}' 행에 아래로 합친 칸이 있어 채우지 못합니다"
            ));
        }
        self.from_shared |= self.sheets[i].rows[&t]
            .cells
            .values()
            .any(|c| attr(&c.attrs, "t") == Some("s"));
        if items.is_empty() {
            report.blank(&list, None);
            let template = self.sheets[i].rows[&t].clone();
            for (col, w) in &words {
                if w.contains("{{") {
                    let style = Self::style(&template.cells[col]);
                    self.put(i, (t, *col), style, "", &template.attrs)?;
                }
            }
            return Ok(());
        }
        let n = u32::try_from(items.len()).unwrap_or(MAX_ROW);
        if n > MAX_ROW - t {
            return Err(TOO_BIG.to_string());
        }
        let counted = self.counted(i, t);
        let mut series: HashSet<u32> = HashSet::new();
        if n > 1 {
            let free = (1..n)
                .take_while(|k| self.row_is_free(i, t, t + k, &counted))
                .count() as u32;
            // As the form has them, before rows put in move what they name.
            let sheet = &self.sheets[i];
            let chained = |c: u32| sheet.cell(t, c).is_some_and(|c| self.filled(c));
            series = sheet.rows[&t]
                .cells
                .iter()
                .filter_map(|(col, c)| Some((*col, formula_of(c)?.0)))
                .filter(|(col, a)| {
                    let below = formulas_below(sheet, *col, t + 1..=t + free);
                    goes_on(a, t, &below, &chained) == Some(GoesOn::Series)
                })
                .map(|(col, _)| col)
                .collect();
            let rows = Rows {
                at: t + 1,
                count: n - 1 - free,
                row: t,
                last: t + n - 1,
            };
            self.grow(i, &rows, parts)?;
        }
        let template = self.sheets[i].rows[&t].clone();
        let of_items: HashSet<u32> = template
            .cells
            .iter()
            .filter(|(_, c)| self.filled(c))
            .map(|(col, _)| *col)
            .collect();
        let chained = |c: u32| of_items.contains(&c);
        let joined: Vec<(u32, u32)> = self.sheets[i]
            .merges
            .iter()
            .filter(|m| m[0] == t && m[2] == t)
            .map(|m| (m[1], m[3]))
            .collect();
        for (k, item) in items.iter().enumerate() {
            let to = t + k as u32;
            self.sheets[i].join(to, joined.iter().copied());
            for (col, cell) in &template.cells {
                let style = Self::style(cell);
                match words.iter().find(|(c, _)| c == col).map(|(_, w)| w) {
                    Some(w) if w.contains("{{") => {
                        let text = Self::said(w, values, Some((item, &list)), report);
                        let said = has_own_words(w);
                        self.put_said(i, (to, *col), style, &text, &template.attrs, said)?;
                    }
                    _ if k == 0 => {}
                    _ => {
                        let sheet = &self.sheets[i];
                        let own = sheet.cell(to, *col);
                        // Under a cell joined over all the items there is nothing to see.
                        if sheet.joined(to, *col).is_some_and(|m| m[0] != to) {
                            continue;
                        }
                        // A formula or a number the form has on this row is the items' row's
                        // filled down (`row_is_free`): written again, since rows put in
                        // above it left it counting from the wrong row.
                        let first = counted.iter().find(|n| n.0 == *col).map(|n| n.1);
                        let copy = match first {
                            Some(first) => Some(Cell {
                                attrs: cell.attrs.clone(),
                                body: format!("<v>{}</v>", first + k as f64),
                                changed: true,
                            }),
                            None if !has_formula(&cell.body)
                                && own.is_some_and(|c| self.filled(c)) =>
                            {
                                None
                            }
                            None => moved_cell(cell, t, to, &chained, series.contains(col)),
                        };
                        if let Some(copy) = copy {
                            let copy = in_look_of(copy, own);
                            self.set(i, (to, *col), &template.attrs, copy);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// A table from a `{{표}}` cell rightwards and downwards, over cells the form left
    /// empty and rows put in where they run out: each keeps the form's own look there,
    /// else that of the form's first row under it, else the `{{표}}` cell's. Where the
    /// form's cells are joined, a value goes in each cell that shows.
    fn table(
        &mut self,
        i: usize,
        (r, col): (u32, u32),
        anchor: &Cell,
        rows: &[Vec<String>],
        name: &str,
        parts: &mut [Part],
    ) -> Result<(), String> {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0).max(1) as u32;
        let height = u32::try_from(rows.len()).unwrap_or(MAX_ROW).max(1);
        if height > MAX_ROW - r || width > MAX_COL - col + 1 {
            return Err(TOO_BIG.to_string());
        }
        let cramped = || {
            let place = format!("{{{{{name}}}}}");
            format!("양식의 '{place}' 칸 오른쪽·아래에 빈 칸이 모자랍니다")
        };
        // A `{{표}}` cell joined over the table's place is parted again: the table's own
        // cells take it up. It stays joined where the rows below are joined the same and
        // go on after it: then it is the table's first column.
        let own = self.sheets[i]
            .merges
            .iter()
            .position(|m| m[0] == r && m[1] == col);
        let mut parted = false;
        if let Some(k) = own {
            let m = self.sheets[i].merges[k];
            let sheet = &self.sheets[i];
            let goes_on = |row: u32| {
                sheet
                    .rows
                    .get(&row)
                    .is_some_and(|row| row.cells.range(m[3] + 1..).next().is_some())
            };
            let column = m[2] == r
                && height > 1
                && goes_on(r + 1)
                && sheet
                    .shown(r + 1, col, width)
                    .is_some_and(|cells| cells[0] == (m[1], m[3]));
            if !column {
                self.sheets[i].merges.remove(k);
                parted = true;
            }
        }
        let sheet = &self.sheets[i];
        let empty = |row: u32, cells: &[(u32, u32)]| {
            let (from, to) = (cells[0].0, cells[cells.len() - 1].1);
            sheet
                .rows
                .get(&row)
                .is_none_or(|row| !row.cells.range(from..=to).any(|(_, c)| self.filled(c)))
        };
        let below = (height > 1)
            .then(|| sheet.shown(r + 1, col, width))
            .flatten()
            .filter(|cells| empty(r + 1, cells));
        let pattern = match (parted, &below) {
            (true, Some(cells)) => cells.clone(),
            (true, None) => (col..col + width).map(|c| (c, c)).collect(),
            (false, _) => sheet.shown(r, col, width).ok_or_else(cramped)?,
        };
        let last_col = pattern[pattern.len() - 1].1;
        let first_row_free = sheet.rows.get(&r).is_none_or(|row| {
            !row.cells
                .range(col..=last_col)
                .any(|(c, cell)| *c != col && self.filled(cell))
        }) && sheet
            .merges
            .iter()
            .filter(|m| (m[0]..=m[2]).contains(&r) && m[1] <= last_col && m[3] >= col)
            .all(|m| m[0] == m[2] && pattern.contains(&(m[1], m[3])));
        if !first_row_free {
            return Err(cramped());
        }
        let free = (1..height)
            .take_while(|k| {
                sheet.shown(r + k, col, width).as_ref() == Some(&pattern) && empty(r + k, &pattern)
            })
            .count() as u32;
        // The formulas beside the table on the form's own rows for it: those that go on
        // from its first (`=B3*C3`, `=B4*C4`) do so on the rows put in too.
        let outside = |c: u32| !(col..=last_col).contains(&c);
        let first_line: Vec<(u32, String)> = (free > 0)
            .then(|| sheet.rows.get(&(r + 1)))
            .flatten()
            .into_iter()
            .flat_map(|row| &row.cells)
            .filter(|(c, _)| outside(**c))
            .filter_map(|(c, cell)| Some((*c, formula_of(cell)?.0)))
            .collect();
        let of_items: HashSet<u32> = (col..=last_col)
            .chain(first_line.iter().map(|f| f.0))
            .collect();
        let chained = |c: u32| of_items.contains(&c);
        let going_on: HashMap<u32, GoesOn> = first_line
            .iter()
            .filter_map(|(c, a)| {
                let below = formulas_below(sheet, *c, r + 2..=r + free);
                // On every one of the rows.
                (below.len() as u32 == free - 1)
                    .then(|| goes_on(a, r + 1, &below, &chained))
                    .flatten()
                    .map(|how| (*c, how))
            })
            .collect();
        let put_in = height - 1 - free;
        if height > 1 {
            // After the form's own first row, so a total over its empty rows takes in the
            // new ones.
            let row = if free > 0 { r + 1 } else { r };
            let new = Rows {
                at: row + 1,
                count: height - 1 - free,
                row,
                last: r + height - 1,
            };
            self.grow(i, &new, parts)?;
        }
        let anchor_style = Self::style(anchor);
        let row_attrs = self.sheets[i].rows[&r].attrs.clone();
        let line = (free > 0)
            .then(|| self.sheets[i].rows.get(&(r + 1)).cloned())
            .flatten();
        for (k, cells) in rows.iter().enumerate() {
            let to = r + k as u32;
            self.sheets[i].join(to, pattern.iter().copied());
            for (j, (c0, c1)) in pattern.iter().enumerate() {
                let value = cells.get(j).map_or("", String::as_str);
                let look = |c: u32| {
                    let own = self.sheets[i].cell(to, c).and_then(Self::style);
                    let line = line.as_ref().filter(|_| k > 0);
                    own.or_else(|| line?.cells.get(&c).and_then(Self::style))
                };
                let attrs = line
                    .as_ref()
                    .filter(|_| k > 0)
                    .map_or(&row_attrs, |l| &l.attrs);
                let style = if (k, j) == (0, 0) {
                    anchor_style.clone()
                } else {
                    look(*c0).or_else(|| anchor_style.clone())
                };
                // The rest of a joined cell holds its lines.
                let rest: Vec<(u32, String)> = (c0 + 1..=*c1)
                    .filter(|c| self.sheets[i].cell(to, *c).is_none())
                    .filter_map(|c| Some((c, look(c)?)))
                    .collect();
                let attrs = attrs.clone();
                self.put(i, (to, *c0), style, value, &attrs)?;
                for (c, style) in rest {
                    self.put(i, (to, c), Some(style), "", &attrs)?;
                }
            }
            // A row put in goes on beside the table as the form's own does, its formulas
            // too: without them its amounts were missing from the total (12-22, F1).
            let Some(line) = line.as_ref().filter(|_| k > 1) else {
                continue;
            };
            let new = (2..2 + put_in).contains(&(k as u32));
            for (c, cell) in &line.cells {
                let own = self.sheets[i].cell(to, *c).cloned();
                if !outside(*c) {
                    continue;
                }
                let how = going_on.get(c);
                if has_formula(&cell.body) && (how.is_some() || (new && own.is_none())) {
                    let series = how == Some(&GoesOn::Series);
                    if let Some(copy) = moved_cell(cell, r + 1, to, &chained, series) {
                        let copy = in_look_of(copy, own.as_ref());
                        self.set(i, (to, *c), &line.attrs, copy);
                    }
                    continue;
                }
                if !new || own.is_some() {
                    continue;
                }
                if let Some(style) = Self::style(cell) {
                    self.put(i, (to, *c), Some(style), "", &line.attrs)?;
                }
            }
        }
        Ok(())
    }

    /// Puts rows into a sheet, and moves with them everything in the workbook that names
    /// its rows.
    fn grow(&mut self, i: usize, rows: &Rows, parts: &mut [Part]) -> Result<(), String> {
        let sheet = &mut self.sheets[i];
        let name = sheet.name.clone();
        if rows.count > 0 {
            if sheet
                .rows
                .last_key_value()
                .is_some_and(|(r, _)| *r > MAX_ROW - rows.count)
            {
                return Err(TOO_BIG.to_string());
            }
            sheet.rows = std::mem::take(&mut sheet.rows)
                .into_iter()
                .map(|(r, row)| (rows.moved(r), row))
                .collect();
        }
        for m in &mut sheet.merges {
            // One over the items' row and others is over all the items; one on it alone is
            // each item's own.
            (m[0], m[2]) = if m[0] == m[2] {
                (rows.moved(m[0]), rows.moved(m[2]))
            } else {
                rows.span(m[0], m[2])
            };
        }
        for (k, sheet) in self.sheets.iter_mut().enumerate() {
            let own = k == i;
            sheet.changed |= own;
            let listed = listed(sheet);
            for (r, row) in &mut sheet.rows {
                let items = own && (rows.row..=rows.last).contains(r);
                for (c, cell) in &mut row.cells {
                    let reach = if items {
                        Reach::Fixed
                    } else if listed.contains(&(*r, *c)) {
                        Reach::Listed
                    } else {
                        Reach::All
                    };
                    let Some(f) = FORMULA.captures(&cell.body) else {
                        continue;
                    };
                    let text = unescape(f.get(2).map_or("", |m| m.as_str()));
                    let new = grown(&text, own, &name, rows, reach);
                    let attrs = if own {
                        let attrs = edit_attr(&f[1], "ref", |v| moved_areas(v, rows, Spread::None));
                        let attrs = edit_attr(&attrs, "r1", |v| moved_areas(v, rows, Spread::None));
                        edit_attr(&attrs, "r2", |v| moved_areas(v, rows, Spread::None))
                    } else {
                        f[1].to_string()
                    };
                    if new != text || attrs != f[1] {
                        let at = f.get(0).expect("the whole match").range();
                        let new = format!("<f{attrs}>{}</f>", escaped(&new));
                        cell.body.replace_range(at, &new);
                        sheet.changed = true;
                    }
                }
            }
            for xml in [&mut sheet.before, &mut sheet.after] {
                let new = moved_extras(xml, own, &name, rows);
                if *xml != new {
                    *xml = new;
                    sheet.changed = true;
                }
            }
        }
        grow_parts(parts, &self.sheets[i].part, &name, rows);
        Ok(())
    }

    /// The words of a table's header cells are its columns' names: a workbook whose two
    /// differ opens as damaged.
    fn name_columns(&mut self, i: usize, parts: &mut [Part]) {
        static TABLE: LazyLock<Regex> = LazyLock::new(|| tags("table"));
        static COLUMN: LazyLock<Regex> = LazyLock::new(|| tags("tableColumn"));
        for (kind, part) in related(parts, &self.sheets[i].part) {
            let Some(xml) = (kind == "table").then(|| text_of(parts, &part)).flatten() else {
                continue;
            };
            let Some(tag) = TABLE.find(&xml).map(|t| t.as_str().to_string()) else {
                continue;
            };
            let Some(area) = attr(&tag, "ref").and_then(area_of) else {
                continue;
            };
            if attr(&tag, "headerRowCount") == Some("0") {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            let mut heads: Vec<Option<String>> = Vec::new();
            for (k, t) in COLUMN.find_iter(&xml).enumerate() {
                let written = unescape(attr(t.as_str(), "name").unwrap_or(""));
                let at = (area[0], area[1] + k as u32);
                let cell = self.sheets[i]
                    .cell(at.0, at.1)
                    .filter(|c| c.changed)
                    .cloned();
                let Some(cell) = cell else {
                    names.push(written.to_lowercase());
                    heads.push(None);
                    continue;
                };
                let words = match self.words(&cell) {
                    Some(w) => w,
                    None => RESULT
                        .captures(&cell.body)
                        .and_then(|v| v.get(1))
                        .map_or(String::new(), |v| v.as_str().to_string()),
                };
                let base = if words.trim().is_empty() {
                    format!("{}", k + 1)
                } else {
                    words
                };
                let mut name = base.clone();
                let mut n = 2;
                while names.contains(&name.to_lowercase()) {
                    name = format!("{base}{n}");
                    n += 1;
                }
                names.push(name.to_lowercase());
                let attrs = format!("{} t=\"inlineStr\"", without_attr(&cell.attrs, "t"));
                let body = format!(
                    "<is><t xml:space=\"preserve\">{}</t></is>",
                    crate::filegen::xml(&name)
                );
                let head = Cell {
                    attrs,
                    body,
                    changed: true,
                };
                self.set(i, at, "", head);
                heads.push(Some(name));
            }
            if heads.iter().all(Option::is_none) {
                continue;
            }
            let mut heads = heads.into_iter();
            let new = COLUMN.replace_all(&xml, |c: &regex::Captures<'_>| {
                match heads.next().flatten() {
                    Some(name) => edit_attr(&c[0], "name", |_| {
                        crate::filegen::xml(&name.replace('\n', "_x000a_"))
                    }),
                    None => c[0].to_string(),
                }
            });
            let new = new.into_owned();
            set_text(parts, &part, new);
        }
    }

    /// Works out again the formulas the filled cells reach, and keeps their results in
    /// the file; where that cannot be done here, the form's old result is taken out.
    fn work_out(&mut self) {
        let formulas: Vec<(usize, u32, u32)> = self
            .sheets
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                s.rows.iter().flat_map(move |(r, row)| {
                    row.cells
                        .iter()
                        .filter(|(_, c)| has_formula(&c.body))
                        .map(move |(c, _)| (i, *r, *c))
                })
            })
            .collect();
        for at in formulas {
            if !self.is_reached(at) {
                continue;
            }
            let result = crate::sheetcalc::Book::value(self, at.0, at.1, at.2);
            let sheet = &mut self.sheets[at.0];
            let Some(cell) = sheet
                .rows
                .get_mut(&at.1)
                .and_then(|row| row.cells.get_mut(&at.2))
            else {
                continue;
            };
            let (kind, shown) = match result {
                Ok(Val::Num(n)) => ("", n.to_string()),
                Ok(Val::Blank) => ("", "0".to_string()),
                Ok(Val::Text(t)) if t.encode_utf16().count() <= crate::filegen::CELL_UNITS => {
                    (" t=\"str\"", crate::filegen::xml(&t))
                }
                Ok(Val::Bool(b)) => (" t=\"b\"", u8::from(b).to_string()),
                Ok(Val::Error(e)) => (" t=\"e\"", crate::filegen::xml(&e)),
                Ok(Val::Text(_)) | Err(Unknown) => ("", String::new()),
            };
            cell.attrs = format!("{}{kind}", without_attr(&cell.attrs, "t"));
            let formula = RESULT.replace_all(&cell.body, "").into_owned();
            cell.body = if shown.is_empty() && kind.is_empty() {
                formula
            } else {
                format!("{formula}<v>{shown}</v>")
            };
            sheet.changed = true;
        }
    }

    /// Whether a filled cell can change a formula's result.
    fn is_reached(&mut self, at: (usize, u32, u32)) -> bool {
        if let Some(known) = self.reached.get(&at) {
            return *known;
        }
        let Some(cell) = self.sheets[at.0].cell(at.1, at.2) else {
            return false;
        };
        if cell.changed {
            return true;
        }
        let Some((formula, _)) = formula_of(cell) else {
            return false;
        };
        if self.depth >= MAX_CHAIN {
            return true;
        }
        // In a circle, no by itself.
        self.reached.insert(at, false);
        let (areas, unseen) = names_in(&formula, at.0, self);
        self.depth += 1;
        let mut reached = unseen;
        for area in areas {
            if reached {
                break;
            }
            reached = match crate::sheetcalc::Book::cells(self, area) {
                Some(cells) => cells
                    .into_iter()
                    .any(|(r, c)| self.is_reached((area.sheet, r, c))),
                None => true,
            };
        }
        self.depth -= 1;
        self.reached.insert(at, reached);
        reached
    }
}

/// How many formulas may wait for one another's results.
const MAX_CHAIN: usize = 60;
/// Cells read for a workbook's formulas at most (a sum per row over the rows above it).
const MAX_READS: usize = 5_000_000;
/// The stack formulas are worked out on: they call one another.
const STACK: usize = 64 << 20;

impl crate::sheetcalc::Book for Book {
    fn sheet(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        self.sheets
            .iter()
            .position(|s| !s.name.is_empty() && s.name.to_lowercase() == name)
    }

    fn name(&self, name: &str) -> Option<String> {
        self.names.get(&name.to_lowercase()).cloned()
    }

    fn cells(&mut self, area: Area) -> Option<Vec<(u32, u32)>> {
        let mut out = Vec::new();
        for (r, row) in self.sheets[area.sheet]
            .rows
            .range(area.rows.0..=area.rows.1)
        {
            self.reads += 1;
            out.extend(
                row.cells
                    .range(area.cols.0..=area.cols.1)
                    .map(|(c, _)| (*r, *c)),
            );
            if self.reads + out.len() > MAX_READS {
                self.reads = MAX_READS;
                return None;
            }
        }
        self.reads += out.len();
        Some(out)
    }

    fn value(&mut self, sheet: usize, row: u32, col: u32) -> Result<Val, Unknown> {
        let at = (sheet, row, col);
        if let Some(known) = self.results.get(&at) {
            return known.clone();
        }
        let Some(cell) = self.sheets[sheet].cell(row, col) else {
            return Ok(Val::Blank);
        };
        if let Some((formula, plain)) = formula_of(cell)
            && self.is_reached(at)
        {
            if !plain || self.depth >= MAX_CHAIN {
                return Err(Unknown);
            }
            // In a circle: not worked out.
            self.results.insert(at, Err(Unknown));
            self.depth += 1;
            let result = worked_out(&formula, sheet, self);
            self.depth -= 1;
            self.results.insert(at, result.clone());
            return result;
        }
        let cell = self.sheets[sheet].cell(row, col).ok_or(Unknown)?;
        let kept = RESULT
            .captures(&cell.body)
            .and_then(|v| v.get(1))
            .map(|v| unescape(v.as_str()));
        Ok(match (attr(&cell.attrs, "t"), kept) {
            (Some("s" | "inlineStr"), _) => match self.words(cell) {
                Some(w) => Val::Text(w),
                None => Val::Blank,
            },
            // A formula with no result kept in the file.
            (_, None) if has_formula(&cell.body) => return Err(Unknown),
            (_, None) => Val::Blank,
            (Some("str" | "d"), Some(v)) => Val::Text(v),
            (Some("b"), Some(v)) => Val::Bool(v.trim() == "1"),
            (Some("e"), Some(v)) => Val::Error(v),
            (_, Some(v)) => Val::Num(v.trim().parse().map_err(|_| Unknown)?),
        })
    }

    fn subtotal(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.sheets[sheet]
            .cell(row, col)
            .and_then(formula_of)
            .is_some_and(|(f, _)| f.to_ascii_uppercase().contains("SUBTOTAL("))
    }

    fn hides_rows(&self, sheet: usize) -> bool {
        self.sheets[sheet]
            .rows
            .values()
            .any(|r| matches!(attr(&r.attrs, "hidden"), Some("1" | "true")))
    }

    fn today(&self) -> f64 {
        let from = if self.from_1904 {
            (1904, 1, 1)
        } else {
            (1899, 12, 30)
        };
        let from = chrono::NaiveDate::from_ymd_opt(from.0, from.1, from.2).expect("a real day");
        (chrono::Local::now().date_naive() - from).num_days() as f64
    }
}

/// The parts besides the sheets that name rows of the sheet rows were put into.
fn grow_parts(parts: &mut [Part], sheet_part: &str, name: &str, rows: &Rows) {
    static TABLE: LazyLock<Regex> =
        LazyLock::new(|| tags("table|autoFilter|sortState|sortCondition"));
    static TABLE_FORMULA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(<(?:calculatedColumnFormula|totalsRowFormula)(?:\s[^>]*)?>)([^<]*)(</)")
            .unwrap()
    });
    static NOTE: LazyLock<Regex> = LazyLock::new(|| tags("comment|threadedComment"));
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<definedName\b[^>]*>)([^<]*)(</)").unwrap());
    static CHART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<(?:\w+:)?f(?:\s[^>]*)?>)([^<]*)(</)").unwrap());
    static PIVOT: LazyLock<Regex> = LazyLock::new(|| tags("worksheetSource"));
    let formulas = |xml: &str, tag: &Regex, own: bool| {
        tag.replace_all(xml, |c: &regex::Captures<'_>| {
            let f = grown(&unescape(&c[2]), own, name, rows, Reach::All);
            format!("{}{}{}", &c[1], escaped(&f), &c[3])
        })
        .into_owned()
    };
    let own: Vec<(String, String)> = related(parts, sheet_part);
    for part in parts.iter_mut() {
        let kind = own
            .iter()
            .find(|(_, p)| *p == part.name)
            .map(|(k, _)| k.as_str());
        let chart = part.name.starts_with("xl/charts/chart") && part.name.ends_with(".xml");
        let pivot = part.name.starts_with("xl/pivotCache/pivotCacheDefinition");
        let book = part.name == "xl/workbook.xml";
        if kind.is_none() && !chart && !pivot && !book {
            continue;
        }
        let xml = String::from_utf8_lossy(&part.bytes).into_owned();
        let new = match kind {
            Some("table") => {
                let xml = replace_tags(&xml, &TABLE, |t| {
                    edit_attr(t, "ref", |v| moved_areas(v, rows, Spread::Ranges))
                });
                formulas(&xml, &TABLE_FORMULA, true)
            }
            Some("comments" | "threadedComment") => replace_tags(&xml, &NOTE, |t| {
                edit_attr(t, "ref", |v| moved_areas(v, rows, Spread::None))
            }),
            Some("drawing") => moved_drawing(&xml, rows),
            Some("vmlDrawing") => moved_boxes(&xml, rows),
            _ if chart => formulas(&xml, &CHART, false),
            _ if pivot => replace_tags(&xml, &PIVOT, |t| {
                let here = attr(t, "sheet")
                    .is_some_and(|s| unescape(s).to_lowercase() == name.to_lowercase());
                if here {
                    edit_attr(t, "ref", |v| moved_areas(v, rows, Spread::Ranges))
                } else {
                    t.to_string()
                }
            }),
            _ if book => formulas(&xml, &NAME, false),
            _ => continue,
        };
        if new != xml {
            part.bytes = new.into_bytes();
        }
    }
}

/// The defined names of the whole workbook, with their formulas.
fn defined_names(book: &str) -> HashMap<String, String> {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<definedName\b[^>]*>)([^<]*)</").unwrap());
    NAME.captures_iter(book)
        .filter(|c| attr(&c[1], "localSheetId").is_none())
        .filter_map(|c| {
            let name = unescape(attr(&c[1], "name")?).to_lowercase();
            Some((name, unescape(&c[2])))
        })
        .collect()
}

/// Page headers and footers: `&L`, `&C`, `&R` part them, `&14` is a size.
fn fill_page_words(xml: &str, values: &Values, report: &mut Report) -> Result<String, String> {
    static LINES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(<(?:oddHeader|oddFooter|evenHeader|evenFooter|firstHeader|firstFooter)\b[^>]*>)([^<]*)(</)",
        )
        .unwrap()
    });
    let mut out = String::with_capacity(xml.len());
    let mut from = 0;
    for c in LINES.captures_iter(xml) {
        let words = unescape(&c[2]);
        if !words.contains("{{") {
            continue;
        }
        let mut line = String::new();
        let mut at = 0;
        for (a, b, name) in places(&words) {
            line.push_str(&words[at..a]);
            if let Some(got) = resolve(&name, values, None, None, report) {
                let value = got.plain().replace('&', "&&");
                // `&14` and `2026` would read as a size of 142026.
                let digits = line.trim_end_matches(|c: char| c.is_ascii_digit());
                if digits.ends_with('&')
                    && !digits.ends_with("&&")
                    && value.starts_with(|c: char| c.is_ascii_digit())
                {
                    line.push(' ');
                }
                line.push_str(&value);
            }
            at = b;
        }
        line.push_str(&words[at..]);
        // More than Excel takes there, and the file does not open.
        if line.encode_utf16().count() > 255 {
            return Err("양식의 머리글·바닥글에 넣을 글이 너무 깁니다 (255자까지)".to_string());
        }
        let m = c.get(2).expect("the words");
        out.push_str(&xml[from..m.start()]);
        out.push_str(&crate::filegen::xml(&line));
        from = m.end();
    }
    out.push_str(&xml[from..]);
    Ok(out)
}

pub(crate) fn fill_excel(
    parts: &mut Vec<Part>,
    values: &Values,
    ink: &crate::reportview::Ink,
    report: &mut Report,
) -> Result<(), String> {
    // A sheet's name is in every formula that uses it.
    let named: Vec<String> = sheet_list(parts)
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n.contains("{{"))
        .collect();
    if !named.is_empty() {
        let names = named.join(", ");
        return Err(format!("시트 이름의 자리는 채우지 못합니다: {names}"));
    }
    if let Some(types) = text_of(parts, "[Content_Types].xml") {
        set_text(
            parts,
            "[Content_Types].xml",
            types.replace(
                "spreadsheetml.template.main+xml",
                "spreadsheetml.sheet.main+xml",
            ),
        );
    }
    let mut book = Book::read(parts);
    for i in 0..book.sheets.len() {
        book.fill(i, values, report, parts)?;
        let sheet = &book.sheets[i];
        let after = fill_page_words(&sheet.after, values, report)?;
        if after != sheet.after {
            book.sheets[i].after = after;
            book.sheets[i].changed = true;
        }
        book.name_columns(i, parts);
    }
    for part in parts.iter_mut() {
        let Some(dialect) = loose_words(&part.name) else {
            continue;
        };
        let xml = String::from_utf8_lossy(&part.bytes).into_owned();
        if xml.contains('{') {
            let filled = fill_runs(&xml, dialect, values, None, None, ink, report);
            if filled != xml {
                part.bytes = filled.into_bytes();
            }
        }
    }
    if !book.sheets.iter().any(|s| s.changed) {
        return Ok(());
    }
    if let Some(xml) = text_of(parts, "xl/workbook.xml") {
        book.names = defined_names(&xml);
    }
    let worked = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(scope, || book.work_out())
            .map(|t| t.join().is_ok())
            .unwrap_or(false)
    });
    if !worked {
        return Err("양식의 수식을 계산하지 못했습니다".to_string());
    }
    for sheet in book.sheets.iter().filter(|s| s.changed) {
        set_text(parts, &sheet.part, sheet.write());
    }
    if book.formats.len() > book.own_formats
        && let Some(xml) = text_of(parts, "xl/styles.xml")
    {
        let xml = with_codes(&xml, &book.new_codes);
        let all = FORMATS.replace(&xml, |c: &regex::Captures| {
            format!(
                "<cellXfs{} count=\"{}\">{}{}</cellXfs>",
                without_attr(&c[1], "count"),
                book.formats.len(),
                &c[2],
                book.formats[book.own_formats..].concat()
            )
        });
        set_text(parts, "xl/styles.xml", all.into_owned());
    }
    // The formulas are worked out again when the file opens, for those left out here; the
    // old order of working them out is taken out with them.
    parts.retain(|p| p.name != "xl/calcChain.xml");
    if let Some(types) = text_of(parts, "[Content_Types].xml") {
        static CHAIN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"<Override\b[^>]*/xl/calcChain\.xml"[^>]*/>"#).unwrap());
        set_text(
            parts,
            "[Content_Types].xml",
            CHAIN.replace_all(&types, "").into_owned(),
        );
    }
    if let Some(rels) = text_of(parts, "xl/_rels/workbook.xml.rels") {
        static CHAIN_REL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"<Relationship\b[^>]*calcChain\.xml"[^>]*/>"#).unwrap());
        set_text(
            parts,
            "xl/_rels/workbook.xml.rels",
            CHAIN_REL.replace_all(&rels, "").into_owned(),
        );
    }
    if let Some(book) = text_of(parts, "xl/workbook.xml") {
        set_text(parts, "xl/workbook.xml", full_calc(&book));
    }
    if book.from_shared
        && let Some(sst) = text_of(parts, "xl/sharedStrings.xml")
    {
        // Cells that named a string hold their own words now: the count of uses is off.
        static COUNT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"(<sst\b[^>]*?)\s+count="\d+""#).unwrap());
        set_text(
            parts,
            "xl/sharedStrings.xml",
            COUNT.replace(&sst, "$1").into_owned(),
        );
    }
    Ok(())
}

/// A workbook's styles with number formats added.
fn with_codes(xml: &str, codes: &[(u32, String)]) -> String {
    static CODES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<numFmts\b[^>]*?(?:/>|>(.*?)</numFmts>)").unwrap());
    static SHEET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<styleSheet\b[^>]*>").unwrap());
    if codes.is_empty() {
        return xml.to_string();
    }
    let new: String = codes
        .iter()
        .map(|(id, code)| {
            let code = crate::filegen::xml(code);
            format!("<numFmt numFmtId=\"{id}\" formatCode=\"{code}\"/>")
        })
        .collect();
    let (at, had) = match (CODES.captures(xml), SHEET.find(xml)) {
        (Some(c), _) => (
            c.get(0).expect("the whole match").range(),
            c.get(1).map_or("", |m| m.as_str()),
        ),
        // They come first.
        (None, Some(open)) => (open.end()..open.end(), ""),
        (None, None) => return xml.to_string(),
    };
    let count = had.matches("<numFmt ").count() + codes.len();
    format!(
        "{}<numFmts count=\"{count}\">{had}{new}</numFmts>{}",
        &xml[..at.start],
        &xml[at.end..]
    )
}

/// Parts with drawn words: text boxes, chart titles, SmartArt.
pub(crate) fn drawn_words(name: &str) -> bool {
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(xl|word)/(drawings/drawing|charts/chart|diagrams/(data|drawing))\w*\.xml$")
            .unwrap()
    });
    PART.is_match(name)
}

/// How the words outside the cells are written in a part that has some: text boxes, chart
/// titles, notes.
fn loose_words(part: &str) -> Option<&'static Dialect> {
    if drawn_words(part) {
        Some(&DRAWN)
    } else if part.starts_with("xl/comments") {
        Some(&NOTES)
    } else {
        None
    }
}

/// The words with places in a workbook, in the order they are read: each cell's row (its
/// repeated row's words together) and page headers, then text boxes, chart titles, notes.
/// All that `fill_excel` fills, so a node made for a form's places leaves none out.
pub(crate) fn words_with_places(parts: &[Part]) -> Vec<String> {
    let book = Book::read(parts);
    let mut out: Vec<String> = sheet_list(parts).into_iter().map(|(n, _)| n).collect();
    for sheet in &book.sheets {
        for row in sheet.rows.values() {
            let words: Vec<String> = row
                .cells
                .values()
                .filter_map(|c| book.words(c).or_else(|| Some(formula_of(c)?.0)))
                .filter(|w| w.contains("{{"))
                .collect();
            if words
                .iter()
                .any(|w| places(w).iter().any(|p| mark(&p.2).is_some()))
            {
                out.push(words.join(" "));
            } else {
                out.extend(words);
            }
        }
        if let Some(i) = sheet.after.find("<headerFooter") {
            out.push(unescape(&sheet.after[i..]));
        }
    }
    for part in parts {
        if let Some(dialect) = loose_words(&part.name) {
            let xml = String::from_utf8_lossy(&part.bytes);
            out.extend(crate::formfill::run_words(&xml, dialect));
        }
    }
    out.retain(|w| w.contains("{{"));
    out
}

/// `fullCalcOnLoad` on the workbook's `calcPr`, which goes after the defined names.
fn full_calc(book: &str) -> String {
    static CALC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<calcPr\b[^>]*?(/?)>").unwrap());
    static FULL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"fullCalcOnLoad="[^"]*""#).unwrap());
    if let Some(m) = CALC.find(book) {
        let tag = m.as_str();
        let new = if FULL.is_match(tag) {
            FULL.replace(tag, "fullCalcOnLoad=\"1\"").into_owned()
        } else {
            let cut = if tag.ends_with("/>") {
                tag.len() - 2
            } else {
                tag.len() - 1
            };
            format!(
                "{} fullCalcOnLoad=\"1\"{}",
                tag[..cut].trim_end(),
                &tag[cut..]
            )
        };
        return format!("{}{}{}", &book[..m.start()], new, &book[m.end()..]);
    }
    for after in [
        "</definedNames>",
        "</externalReferences>",
        "</functionGroups>",
        "</sheets>",
        "<sheets/>",
    ] {
        if let Some(i) = book.find(after) {
            let at = i + after.len();
            return format!(
                "{}<calcPr fullCalcOnLoad=\"1\"/>{}",
                &book[..at],
                &book[at..]
            );
        }
    }
    book.to_string()
}

#[cfg(test)]
mod r1224 {
    /// 2026-12-24, P6: the unit goes before the number of each section, not into it.
    #[test]
    fn r1224_p6_unit_lands_inside_the_number() {
        let got = super::with_unit(r##"#,##0;"△"#,##0"##, "₩", true);
        assert!(!got.contains(r##"##"₩"0"##), "{got}");
        let got = super::with_unit(r##""약 "#,##0"##, "$", true);
        assert!(!got.contains(r##"##"$"0"##), "{got}");
    }
}
