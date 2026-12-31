//! Data analysis computed on this PC: tables from attached files (CSV, TSV, xlsx, JSON,
//! JSONL) or from the inputs (delimited text or a markdown table), each column profiled
//! (kind, blanks, distinct values, min/max/mean/median/standard deviation, most common
//! values, outliers), correlations between number columns, and optional group totals.
//! The numbers are exact, so a model that explains them does not have to count.

use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::NaiveDate;
use regex::Regex;

use crate::exec::InputDoc;
use crate::i18n::{Lang, t, translated};

/// Biggest file read for analysis.
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// Most tables (files, sheets, inputs) in one report.
const MAX_TABLES: usize = 10;
/// Most groups listed under a group total.
const MAX_GROUPS: usize = 30;
/// Most correlations listed.
const MAX_CORRELATIONS: usize = 10;
/// Rows and columns of the sample at the end of a table's report.
const SAMPLE_ROWS: usize = 5;
const SAMPLE_COLS: usize = 12;
const SAMPLE_CELL: usize = 40;

/// File types offered for data analysis.
pub const DATA_EXTENSIONS: &[&str] = &["csv", "tsv", "xlsx", "json", "jsonl"];

/// Whether `path` names a file the data nodes read as a table (a dropped one goes to a data
/// node, not to an image card).
pub fn is_data_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    DATA_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// The columns its longest row had, when they were too many to keep (0: all kept).
    pub cut_from: usize,
}

/// Empty cells a table may be filled up with, beside twice the cells it has.
const FILL_MAX: usize = 2_000_000;

/// How many of `width` columns a table of `rows` rows keeps, filled up to that width. One line
/// of 501 cells in a file of 30,000 short ones made 15 million cells (385 MB from 282 KB), and
/// larger files ended the app: such a table keeps its header's columns.
fn kept_width(rows: usize, cells: usize, header: usize, width: usize) -> usize {
    let most = FILL_MAX.max(cells.saturating_mul(2));
    if rows.saturating_mul(width) <= most {
        return width;
    }
    header.clamp(1, width).min((most / rows).max(1))
}

/// What the prompt of a data node may ask for (one per line, `이름: 값`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    /// Totals per value of these columns (`묶기: 지역`).
    pub group_by: Vec<String>,
    /// Only these columns are profiled (`열: 매출, 수량`).
    pub columns: Vec<String>,
}

impl Spec {
    /// Reads the lines it knows; anything else (a question for the model) is left alone.
    pub fn parse(prompt: &str) -> Spec {
        let mut spec = Spec::default();
        for line in prompt.lines() {
            let line = line.replace('：', ":");
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let names = || -> Vec<String> {
                value
                    .split(',')
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                    .collect()
            };
            match key.trim().to_lowercase().as_str() {
                "묶기" | "그룹" | "group" | "group by" => spec.group_by.extend(names()),
                "열" | "columns" | "column" => spec.columns.extend(names()),
                _ => {}
            }
        }
        spec
    }
}

/// Reads every table it can find in the node's files and inputs and reports on each, in
/// the screen's language `lang`. Files it cannot read are named at the top; with no table
/// at all it fails.
pub fn analyze(
    lang: Lang,
    prompt: &str,
    files: &[String],
    inputs: &[InputDoc],
) -> Result<String, String> {
    let spec = Spec::parse(prompt);
    let mut tables: Vec<Table> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    // A workbook read only in part: the last table of its text, and the line saying so.
    let mut cut: Vec<(usize, String)> = Vec::new();
    let mut add = |tables: &mut Vec<Table>, found: Vec<Table>, text: &str| {
        let notice = text.lines().find(|l| crate::attach::is_cut_notice(l));
        if let (Some(_), false) = (notice, found.is_empty()) {
            cut.push((
                tables.len() + found.len() - 1,
                crate::attach::cut_notice_in(lang),
            ));
        }
        tables.extend(found);
    };
    for path in files {
        let name = crate::attach::file_name(path);
        match read_file(lang, path) {
            Ok(text) => {
                let found = tables_from_text(lang, &name, &text, false);
                if found.is_empty() {
                    notes.push(t(lang, "{name}: 표를 찾지 못했습니다").replace("{name}", &name));
                }
                add(&mut tables, found, &text);
            }
            Err(e) => notes.push(format!("{name}: {e}")),
        }
    }
    for input in inputs {
        add(
            &mut tables,
            tables_from_text(lang, &input.title, &input.text, true),
            &input.text,
        );
    }
    if tables.is_empty() {
        let mut why = t(
            lang,
            "분석할 표가 없습니다. CSV·TSV·xlsx·JSON 파일을 첨부하거나 표가 담긴 입력을 연결하세요",
        )
        .to_string();
        if !notes.is_empty() {
            why.push_str(&format!(" ({})", notes.join(" · ")));
        }
        return Err(why);
    }
    let mut out = String::new();
    if !notes.is_empty() {
        out.push_str(t(lang, "[읽지 못한 파일]"));
        out.push('\n');
        for n in &notes {
            out.push_str(&format!("- {n}\n"));
        }
        out.push('\n');
    }
    let total = tables.len();
    let reports: Vec<String> = tables
        .iter()
        .take(MAX_TABLES)
        .enumerate()
        .map(|(i, table)| {
            let r = report(lang, table, &spec);
            match cut.iter().find(|(at, _)| *at == i) {
                // Under the table's name and size: its figures are of the rows read only
                // (they read as the whole workbook's).
                Some((_, notice)) => {
                    let at = r.match_indices('\n').nth(1).map_or(r.len(), |(i, _)| i + 1);
                    format!("{}{notice}\n{}", &r[..at], &r[at..])
                }
                None => r,
            }
        })
        .collect();
    out.push_str(&reports.join("\n\n"));
    if total > MAX_TABLES {
        out.push_str("\n\n");
        out.push_str(
            &t(lang, "[표 {total}개 중 앞 {max}개만 분석했습니다]")
                .replace("{total}", &total.to_string())
                .replace("{max}", &MAX_TABLES.to_string()),
        );
    }
    Ok(out)
}

fn read_file(lang: Lang, path: &str) -> Result<String, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| t(lang, "파일을 찾지 못했습니다 ({e})").replace("{e}", &e.to_string()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(t(lang, "파일이 {n}MB보다 큽니다")
            .replace("{n}", &(MAX_FILE_BYTES / 1024 / 1024).to_string()));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| t(lang, "파일을 읽지 못했습니다 ({e})").replace("{e}", &e.to_string()))?;
    crate::attach::text_of(path, &bytes).map_err(|e| translated(lang, &e))
}

/// Tables in a text: the sheets of a workbook (as `attach` reads it), a JSON array or
/// JSON lines, a markdown table, or delimited rows. `strict` (text from another node, not
/// a file) asks for at least two columns, so prose is not taken for a table.
pub fn tables_from_text(lang: Lang, name: &str, text: &str, strict: bool) -> Vec<Table> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut found: Vec<Table> = Vec::new();
    // The sheet of an answer's words may have been moved to the front.
    if text.starts_with("[시트 ") || text.starts_with("[글 ") {
        for (sheet, body) in sheets(text) {
            found.extend(sheet_tables(lang, &format!("{name} · {sheet}"), &body));
        }
    } else if let Some(tables) = json_tables(lang, name, text) {
        found = tables;
    } else if let Some(tables) = markdown_tables(lang, name, text) {
        // Before the JSON look: an answer from "[1] …" to "… [2]" holds its tables too.
        found = tables;
    } else if looks_like_json(text) {
        // JSON that is no table is not comma-separated text either.
    } else if !(strict && prose(text)) {
        found = delimited(lang, name, text, None);
    }
    found.retain(|t| !t.rows.is_empty() && (!strict || t.header.len() >= 2));
    found
}

fn sheets(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut words = false;
    for line in text.lines() {
        // The line a workbook read only in part ends with is no row of its last sheet.
        if crate::attach::is_cut_notice(line) {
            continue;
        }
        if let Some(sheet) = line
            .strip_prefix("[시트 ")
            .and_then(|l| l.strip_suffix(']'))
        {
            out.push((sheet.to_string(), String::new()));
            words = false;
        } else if line.starts_with("[글 ") && line.ends_with(']') {
            // The answer's words, which the app saved beside its tables.
            words = true;
        } else if let Some((_, body)) = out.last_mut().filter(|_| !words) {
            body.push_str(line);
            body.push('\n');
        }
    }
    out
}

fn looks_like_json(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']'))
}

/// A table's name in a text of `many`.
fn part_name(lang: Lang, name: &str, i: usize, many: bool) -> String {
    if !many {
        return name.to_string();
    }
    let table = t(lang, "표 {n}").replace("{n}", &(i + 1).to_string());
    format!("{name} · {table}")
}

fn json_tables(lang: Lang, name: &str, text: &str) -> Option<Vec<Table>> {
    if !text.trim_start().starts_with(['[', '{']) {
        return None;
    }
    let whole = crate::filegen::long_numbers_as_words(text);
    let trimmed = whole.trim();
    let rows: Vec<serde_json::Value> = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<serde_json::Value>>(trimmed).ok()?
    } else if trimmed.starts_with('{') {
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            // One object (an API dump, often pretty-printed): its longest list of rows
            // is the table, else the object is one row. Read as JSON lines, line 1 ("{")
            // failed and the text was split on commas into a table of fragments.
            // pandas `orient="split"`: the header is its own list, the rows are lists.
            Ok(serde_json::Value::Object(map))
                if map.get("columns").and_then(|c| c.as_array()).is_some()
                    && map
                        .get("data")
                        .and_then(|d| d.as_array())
                        .is_some_and(|d| d.iter().all(|r| r.is_array())) =>
            {
                let mut rows = vec![map["columns"].clone()];
                rows.extend(map["data"].as_array().into_iter().flatten().cloned());
                rows
            }
            Ok(serde_json::Value::Object(map)) => {
                let lists: Vec<(&String, &Vec<serde_json::Value>)> = map
                    .iter()
                    .filter_map(|(key, v)| Some((key, v.as_array()?)))
                    .filter(|(_, a)| {
                        !a.is_empty() && a.iter().all(|r| r.is_object() || r.is_array())
                    })
                    .collect();
                match lists.as_slice() {
                    [] => vec![serde_json::Value::Object(map)],
                    [(_, one)] => (*one).clone(),
                    // Each by its own name: only the longest was read, and nothing said there
                    // were more.
                    many => {
                        let tables = many
                            .iter()
                            .filter_map(|(key, a)| {
                                rows_table(lang, &format!("{name} · {key}"), (*a).clone())
                            })
                            .collect();
                        return Some(tables);
                    }
                }
            }
            _ => trimmed
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok())
                .collect::<Option<Vec<_>>>()?,
        }
    } else {
        return None;
    };
    rows_table(lang, name, rows).map(|table| vec![table])
}

/// JSON rows as a table: lists (the first is the header) or objects.
fn rows_table(lang: Lang, name: &str, rows: Vec<serde_json::Value>) -> Option<Table> {
    let cell = |v: &serde_json::Value| match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    // An array of arrays: the first is the header.
    if rows.iter().all(|r| r.is_array()) {
        let mut it = rows.iter().filter_map(|r| r.as_array());
        let header: Vec<String> = it.next()?.iter().map(cell).collect();
        let body = it.map(|r| r.iter().map(cell).collect()).collect();
        return Some(shaped(lang, name, header, body));
    }
    if !rows.iter().all(|r| r.is_object()) {
        return None;
    }
    let mut header: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<&String> = Default::default();
    let mut cells = 0;
    for r in &rows {
        for key in r.as_object()?.keys() {
            cells += 1;
            if seen.insert(key) {
                header.push(key.clone());
            }
        }
    }
    let all = header.len();
    header.truncate(kept_width(rows.len(), cells, all, all));
    let body = rows
        .iter()
        .filter_map(|r| r.as_object())
        .map(|o| {
            header
                .iter()
                .map(|k| o.get(k).map(cell).unwrap_or_default())
                .collect()
        })
        .collect();
    let cut_from = if header.len() < all { all } else { 0 };
    Some(Table {
        cut_from,
        ..shaped(lang, name, header, body)
    })
}

/// `| a | b |` rows with a `|---|---|` line under the header.
/// Every one in the text; the rule line is what a saved file takes for one (`|--|--|` was
/// read as a row, and its columns of numbers as words).
fn markdown_tables(lang: Lang, name: &str, text: &str) -> Option<Vec<Table>> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    // An escaped bar (`\|`, as this app's own reports write it) stays in its cell.
    let split = crate::filegen::cells;
    let mut found: Vec<(Vec<String>, Vec<Vec<String>>)> = Vec::new();
    let mut at = 0;
    while at + 1 < lines.len() {
        if !lines[at].starts_with('|') || !crate::filegen::is_table_rule(lines[at + 1]) {
            at += 1;
            continue;
        }
        let body: Vec<Vec<String>> = lines[at + 2..]
            .iter()
            .take_while(|l| l.starts_with('|'))
            .map(|l| split(l))
            .collect();
        let rows = body.len();
        found.push((split(lines[at]), body));
        at += 2 + rows;
    }
    if found.is_empty() {
        return None;
    }
    let many = found.iter().filter(|(_, body)| !body.is_empty()).count() > 1;
    let tables = found
        .into_iter()
        .enumerate()
        .map(|(i, (header, body))| shaped(lang, &part_name(lang, name, i, many), header, body));
    Some(tables.collect())
}

/// Whether lines with commas are sentences and no rows: the first line, which would name
/// the columns, has no comma or tab, or ends as a sentence does (12-22, V5: two lines of
/// prose were a table).
fn prose(text: &str) -> bool {
    let Some(first) = text.lines().find(|l| !l.trim().is_empty()) else {
        return true;
    };
    if first.contains(['\t', ';', '|']) {
        return false;
    }
    let last = first.rsplit(',').next().unwrap_or("").trim();
    let sentence = last.ends_with(['.', '!', '?', '。', '！', '？', ':']) && last.contains(' ');
    !first.contains(',') || sentence
}

/// Rows split by `delim`, or by whichever of tab, comma, semicolon or bar the first line
/// holds most of. Quotes follow RFC 4180 (`""` inside quotes is one quote). More than one
/// table where blank lines part them (`parted`).
fn delimited(lang: Lang, name: &str, text: &str, delim: Option<char>) -> Vec<Table> {
    let Some(first) = text.lines().find(|l| !l.trim().is_empty()) else {
        return Vec::new();
    };
    let delim = delim.unwrap_or_else(|| {
        let counts = ['\t', ',', ';', '|'].map(|d| (d, first.matches(d).count()));
        let best = counts.into_iter().max_by_key(|(_, n)| *n);
        best.filter(|b| b.1 > 0).map_or(',', |b| b.0)
    });
    let records = parse_records(text, delim);
    let parts = whole_tables(&records);
    let many = parts.len() > 1;
    parts
        .into_iter()
        .enumerate()
        .filter_map(|(i, records)| records_table(lang, &part_name(lang, name, i, many), records))
        .collect()
}

/// The rows of each table in `records`, without the blank ones: `tables_of`, and a table
/// whose parts do not fit together after all (rows of another width) as its parts.
fn whole_tables(records: &[Vec<String>]) -> Vec<Vec<Vec<String>>> {
    let mut out: Vec<Vec<Vec<String>>> = Vec::new();
    let tables = parted(records);
    let many = tables.len() > 1;
    for runs in tables {
        let rows = |run: &[usize]| -> Vec<Vec<String>> {
            run.iter().map(|&i| records[i].clone()).collect()
        };
        let all = rows(&runs.concat());
        if runs.len() == 1 || even(&all) {
            out.push(all);
        } else {
            out.extend(runs.iter().map(|run| rows(run)));
        }
    }
    if many || out.len() > 1 {
        // Excel writes every row as wide as the widest table's.
        for table in &mut out {
            let wide = table.iter().map(|r| row_width(r)).max().unwrap_or(0);
            for r in table {
                r.truncate(wide.max(1));
            }
        }
    }
    out
}

/// A row's cells up to its last one with something in it.
fn row_width(row: &[String]) -> usize {
    row.iter()
        .rposition(|c| !c.trim().is_empty())
        .map_or(0, |i| i + 1)
}

/// Rows enough of the header's width to be one table (`records_table`).
fn even(rows: &[Vec<String>]) -> bool {
    let Some((header, rest)) = rows.split_first() else {
        return true;
    };
    let off = rest.iter().filter(|r| r.len() != header.len()).count();
    header.len() <= 1 || off * 5 <= rest.len()
}

/// The places of each table's rows in `records`, blank rows left out. For whoever reads
/// comma- or tab-separated text of more than one table: the table editor, a file saved
/// again and a table note each read two tables as one (12-24, B3).
pub(crate) fn tables_of(records: &[Vec<String>]) -> Vec<Vec<usize>> {
    parted(records)
        .into_iter()
        .map(|runs| runs.concat())
        .collect()
}

/// Numbers that name columns: years, or `1, 2, 3` on from one. Any two one after another
/// were: `감,5,6` in the middle of a table began another (12-24).
fn number_labels(numbers: &[f64]) -> bool {
    let years = numbers
        .iter()
        .all(|n| n.fract() == 0.0 && (1900.0..=2100.0).contains(n));
    let counted = numbers.len() > 2 && numbers.iter().zip(1..).all(|(n, i)| *n == f64::from(i));
    years || counted
}

/// The tables in `records`, each as its runs of rows between blank ones. After a blank row
/// another table starts where the next rows have a header of their own:
///
/// * two blank rows before it, as this app parts tables in a CSV: a name in its first row,
///   which is as wide as any under it, and another width, or numbers there only as names
///   (`구분,2025,2026`);
/// * one blank row: names in all of the first row and no number, and another width, or
///   numbers under it, and no name that is a value of the table before (`없음`).
///
/// A table with blank rows in it stays one.
fn parted(records: &[Vec<String>]) -> Vec<Vec<Vec<usize>>> {
    let mut gap = 0;
    // The rows between blank ones, each with how many blank ones come before it.
    let mut runs: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if row_width(r) == 0 {
            gap += 1;
            continue;
        }
        match runs.last_mut() {
            Some((_, run)) if gap == 0 => run.push(i),
            _ => runs.push((gap, vec![i])),
        }
        gap = 0;
    }
    let mut out: Vec<Vec<Vec<usize>>> = Vec::new();
    for (gap, run) in runs {
        let starts = out.last().is_none_or(|before| {
            let head = &records[run[0]];
            let wide = row_width(head);
            let numbers: Vec<f64> = head.iter().filter_map(|c| number(c)).collect();
            let names = head[..wide]
                .iter()
                .filter(|c| !c.trim().is_empty() && number(c).is_none())
                .count();
            let other_width = wide != row_width(&records[before[0][0]]);
            if run.len() < 2 || names == 0 {
                return false;
            }
            if gap > 1 {
                return run.iter().all(|&r| row_width(&records[r]) <= wide)
                    && (other_width || numbers.is_empty() || number_labels(&numbers));
            }
            let under = |c: usize| {
                run[1..]
                    .iter()
                    .any(|&r| records[r].get(c).is_some_and(|v| number(v).is_some()))
            };
            let a_value_before = |c: usize| {
                let mut above = before.iter().flatten().skip(1);
                !head[c].trim().is_empty() && above.any(|&r| records[r].get(c) == Some(&head[c]))
            };
            numbers.is_empty()
                && names == wide
                && wide > 1
                && (other_width || ((0..wide).any(under) && !(0..wide).any(a_value_before)))
        });
        match out.last_mut().filter(|_| !starts) {
            Some(table) => table.push(run),
            None => out.push(vec![run]),
        }
    }
    out
}

fn records_table(lang: Lang, name: &str, mut records: Vec<Vec<String>>) -> Option<Table> {
    let title = title_rows(&mut records);
    // Rows of another width than the header: more than a fifth and it is no table.
    if !even(&records) {
        return None;
    }
    let header = records.remove(0);
    Some(shaped(lang, &titled(name, &title), header, records))
}

/// Takes the lines over a table (`2026년 매출 보고서`, `(단위: 만 원)`) off its rows: one cell
/// with words in each, and under them a row of names, two at least. Taken for the header,
/// a title left every column without its name.
fn title_rows(records: &mut Vec<Vec<String>>) -> Vec<String> {
    let filled = |r: &Vec<String>| r.iter().filter(|c| !c.trim().is_empty()).count();
    let over = records.iter().take_while(|r| filled(r) == 1).count();
    let names = records.get(over).is_some_and(|r| {
        let numbers: Vec<f64> = r.iter().filter_map(|c| number(c)).collect();
        numbers.is_empty() || (numbers.len() < filled(r) && number_labels(&numbers))
    });
    // A table of one column has a name of one cell, too.
    if over == 0 || over > 5 || !names || records.len() < over + 2 {
        return Vec::new();
    }
    let titles = records.drain(..over).flatten();
    titles.filter(|c| !c.trim().is_empty()).collect()
}

/// A table's name with the lines over it, which say what it is and in what unit.
fn titled(name: &str, title: &[String]) -> String {
    let mut out = name.to_string();
    for line in title {
        out.push_str(&format!(" · {}", short(line, 60)));
    }
    out
}

/// The tables of a workbook sheet as `attach` writes it: a row a line, cells by tabs, the
/// empty cells at a row's end left off, blank lines where the sheet has empty rows. Every
/// row is a row whatever its width (short rows are padded), and a cell starting with `"` is
/// text: read as delimited text, a mostly empty last column dropped the whole sheet, and a
/// quote merged rows. More than one table where empty rows part them (`parted`): read as
/// one, the amounts of two were added up.
fn sheet_tables(lang: Lang, name: &str, body: &str) -> Vec<Table> {
    let records: Vec<Vec<String>> = body
        .lines()
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect();
    // A title by itself over a blank row goes with the table under it.
    let mut title: Vec<String> = Vec::new();
    let mut found: Vec<(Vec<String>, Vec<Vec<String>>)> = Vec::new();
    for places in tables_of(&records) {
        let mut rows: Vec<Vec<String>> = places.iter().map(|&i| records[i].clone()).collect();
        if let [row] = rows.as_slice() {
            title.extend(row.iter().filter(|c| !c.trim().is_empty()).cloned());
            continue;
        }
        title.extend(title_rows(&mut rows));
        found.push((std::mem::take(&mut title), rows));
    }
    let many = found.len() > 1;
    (found.into_iter().enumerate())
        .map(|(i, (title, mut rows))| {
            let header = rows.remove(0);
            let name = titled(&part_name(lang, name, i, many), &title);
            shaped(lang, &name, header, rows)
        })
        .collect()
}

/// Whether a row's words call it the total, or the average, of others.
fn total_word(cell: &str) -> bool {
    const WORDS: &[&str] = &[
        "합계",
        "총계",
        "총합계",
        "총합",
        "소계",
        "누계",
        "계",
        "평균",
        "전체합계",
        "total",
        "totals",
        "grandtotal",
        "subtotal",
        "sum",
        "average",
        "mean",
        "合計",
        "総計",
        "小計",
        "合计",
        "总计",
        "小计",
        "總計",
        "平均",
    ];
    let word: String = cell
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ':' | '：' | '-'))
        .collect();
    WORDS.contains(&word.to_lowercase().as_str())
}

/// `서울 소계`, `East Total`: the total of one group, when its number bears it out.
fn group_total_word(cell: &str) -> bool {
    const ENDS: &[&str] = &[
        " 소계",
        " 합계",
        " 계",
        " 요약",
        " total",
        " subtotal",
        " 小計",
        " 小计",
    ];
    let cell = cell.trim().to_lowercase();
    ENDS.iter().any(|e| cell.ends_with(e))
}

/// The rows of `rows` that are totals or averages of the others. Counted with them, a sum
/// came out twice what it is. None when nothing would be left.
fn total_rows(rows: &[Vec<String>]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    // The numbers of each column since the last total.
    let mut since: Vec<Vec<f64>> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let words = row.iter().take_while(|c| number(c).is_none());
        let adds_up = || {
            row.iter().enumerate().any(|(c, cell)| {
                let (Some(n), Some(its)) = (number(cell), since.get(c)) else {
                    return false;
                };
                its.len() > 1 && (its.iter().sum::<f64>() - n).abs() <= n.abs() * 1e-9
            })
        };
        let has_number = row.iter().any(|c| number(c).is_some());
        if has_number && words.clone().any(|w| total_word(w))
            || words.clone().any(|w| group_total_word(w)) && adds_up()
        {
            out.push(i);
            since.clear();
            continue;
        }
        since.resize_with(since.len().max(row.len()), Vec::new);
        for (c, cell) in row.iter().enumerate() {
            since[c].extend(number(cell));
        }
    }
    if out.len() == rows.len() {
        out.clear();
    }
    out
}

fn parse_records(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            c if c == delim => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                records.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        records.push(row);
    }
    records.iter_mut().flatten().for_each(unmark);
    records
}

/// Takes off the `'` a CSV or TSV of the app has before what a spreadsheet would run as a
/// formula (`filegen::safe_cell`): read back, the cell is what it was.
pub(crate) fn unmark(cell: &mut String) {
    let start = cell.trim_start_matches('\'');
    if start.len() < cell.len() && start.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        cell.remove(0);
    }
}

/// Names every column (blank ones `열N`, repeats `이름 (2)`) and makes every row as wide as
/// the header.
fn shaped(lang: Lang, name: &str, header: Vec<String>, rows: Vec<Vec<String>>) -> Table {
    let full = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(header.len());
    let cells = rows.iter().map(Vec::len).sum();
    let width = kept_width(rows.len(), cells, header.len(), full);
    let mut names: Vec<String> = Vec::new();
    let mut taken: std::collections::HashSet<String> = Default::default();
    // Where the numbers of a name used again and again go on.
    let mut next: HashMap<String, usize> = HashMap::new();
    for i in 0..width {
        let base = header
            .get(i)
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| t(lang, "열{n}").replace("{n}", &(i + 1).to_string()));
        let mut candidate = base.clone();
        if taken.contains(&candidate) {
            let n = next.entry(base.clone()).or_insert(2);
            while taken.contains(&candidate) {
                candidate = format!("{base} ({n})");
                *n += 1;
            }
        }
        taken.insert(candidate.clone());
        names.push(candidate);
    }
    let rows = rows
        .into_iter()
        .map(|mut r| {
            r.resize(width, String::new());
            r.iter_mut().for_each(|c| *c = c.trim().to_string());
            r
        })
        .collect();
    Table {
        name: name.to_string(),
        header: names,
        rows,
        cut_from: if width < full { full } else { 0 },
    }
}

/// Words that mean "no value" in exported data.
fn blank(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "" | "na" | "n/a" | "#n/a" | "null" | "none" | "nan" | "-" | "—"
    )
}

/// A telephone number with its country (`+821012345678`): read as a number it lost its `+`
/// (12-23, x7). Told from an amount with its sign (`+15000000`) by its ten digits at least,
/// not round ones: the shorter rule made words of a gain beside a loss that stayed a
/// number, and the sum was wrong without a sign of it (12-24, B2). Of eleven or twelve
/// digits, as most telephone numbers have, only a very round one is an amount: an office's
/// often ends in `000`.
pub(crate) fn dialled(t: &str) -> bool {
    t.strip_prefix('+').is_some_and(|d| {
        let round = if matches!(d.len(), 11 | 12) {
            "00000"
        } else {
            "000"
        };
        (10..=15).contains(&d.len())
            && d.bytes().all(|b| b.is_ascii_digit())
            && !d.starts_with('0')
            && !d.ends_with(round)
    })
}

/// Digits that name something: a code with zeros in front (`00123`), more than a number
/// keeps (a card number). Words, as in the workbooks the app writes.
fn names_something(t: &str) -> bool {
    let digits = t.trim_start_matches(['+', '-']);
    digits.bytes().all(|b| b.is_ascii_digit())
        && ((digits.len() > 1 && digits.starts_with('0')) || digits.len() > 15)
}

/// The order of two cells in a sorted column: numbers by value, before words. A code with
/// zeros in front goes by its number too (`007` before `12`), though it is none to add up:
/// among numbers, such codes were all put last (12-24). None: words both.
pub(crate) fn by_value(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    // With its letters where there are more digits than a number keeps (two card numbers).
    fn value(s: &str) -> Option<(f64, &str)> {
        let t = s.trim();
        if let Some(n) = number(t) {
            return Some((n, ""));
        }
        let n = t.parse().ok().filter(|_| names_something(t))?;
        Some((n, if t.len() > 15 { t } else { "" }))
    }
    match (value(a), value(b)) {
        (Some(x), Some(y)) => Some(x.0.total_cmp(&y.0).then(x.1.cmp(y.1))),
        (Some(_), None) => Some(Ordering::Less),
        (None, Some(_)) => Some(Ordering::Greater),
        (None, None) => None,
    }
}

const MONEY: [char; 5] = ['₩', '$', '€', '£', '¥'];
/// The minus signs other than `-`: a typed one, one of a Korean or Japanese keyboard, and △.
const MINUS: [char; 3] = ['\u{2212}', '\u{ff0d}', '△'];

/// A minus as accounts write it: `△1,000`, `−1,000` (U+2212), `(1,000)`, `1,000-`, each with
/// its currency before the sign too (`$(1,000)`, `₩−1,000`: left out of a sum without a word,
/// 12-27, A10). The currency before the sign, and the amount without either. Brackets and a
/// sign at the end only go with an amount with a comma or a currency: `(1)` numbers an item
/// and `(2025)` is a year. `▲` is no minus here: a rise is written so as often as a loss.
pub(crate) fn accounting_minus(t: &str) -> Option<(&str, &str)> {
    let money = t.chars().next().filter(|c| MONEY.contains(c));
    let (money, t) = t.split_at(money.map_or(0, char::len_utf8));
    let t = t.trim_start();
    let amount = |s: &str| {
        let own = s.strip_prefix(MONEY).filter(|_| money.is_empty());
        own.unwrap_or(s).starts_with(|c: char| c.is_ascii_digit())
    };
    if let Some(rest) = t.strip_prefix(MINUS) {
        return Some((money, rest.trim_start())).filter(|(_, s)| amount(s));
    }
    let inside = bracketed(t).or_else(|| sign_last(t))?;
    let marked = !money.is_empty()
        || inside.contains(',')
        || inside.starts_with(MONEY)
        || inside.ends_with('원');
    (marked && amount(inside)).then_some((money, inside))
}

fn bracketed(t: &str) -> Option<&str> {
    let inside = t.strip_prefix(['(', '（'])?.strip_suffix([')', '）'])?;
    Some(inside.trim())
}

fn sign_last(t: &str) -> Option<&str> {
    t.strip_suffix(['-', '\u{2212}', '\u{ff0d}'])
        .map(str::trim_end)
}

/// A cell that may be a minus or not: `▲1,000`, `▼3`, `(500)`, `500-`. A sum with one of them left
/// out, or read the wrong way, is a wrong sum.
pub(crate) fn unsure_sign(cell: &str) -> bool {
    let t = cell.trim();
    let bare = t
        .strip_prefix(['▲', '▼', '▽', '△'])
        .or_else(|| bracketed(t))
        .or_else(|| sign_last(t));
    number(t).is_none() && bare.is_some_and(|s| number(s).is_some())
}

/// A number as people write it in tables: `1,234.5`, `₩3,000`, `12%`, `5원`, and a loss as
/// accounts do (`accounting_minus`).
pub fn number(s: &str) -> Option<f64> {
    static THOUSANDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[+-]?\d{1,3}(,\d{3})+(\.\d+)?$").unwrap());
    let t = s.trim();
    if let Some((_, loss)) = accounting_minus(t) {
        return number(loss).filter(|v| *v >= 0.0).map(|v| -v);
    }
    if dialled(t) || names_something(t) {
        return None;
    }
    // The sign before the currency or after it (`-₩3,000`, `₩-3,000`).
    let (minus, t) = match t.strip_prefix(['-', '\u{2212}']) {
        Some(rest) if rest.starts_with(['₩', '$', '€', '£', '¥']) => (true, rest),
        _ => (false, t),
    };
    let t = t
        .trim_start_matches(['₩', '$', '€', '£', '¥'])
        .trim_end_matches('원')
        .trim_end_matches('%')
        .trim();
    if minus && t.starts_with(['-', '+']) {
        return None;
    }
    if t.is_empty() || t.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E') {
        return None;
    }
    let plain = if THOUSANDS.is_match(t) {
        t.replace(',', "")
    } else {
        t.to_string()
    };
    let v = plain.parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(if minus { -v } else { v })
}

/// A date at the start of a cell (`2026-11-14`, `2026/11/14`, `2026.11.14`, with or
/// without a time after it).
pub fn date(s: &str) -> Option<NaiveDate> {
    let t = s.trim();
    let day = t
        .split([' ', 'T'])
        .next()
        .unwrap_or(t)
        .trim_end_matches('.');
    ["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(day, f).ok())
}

fn boolean(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "true" | "yes" | "y" | "예" | "참" => Some(true),
        "false" | "no" | "n" | "아니오" | "거짓" => Some(false),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number,
    Date,
    Bool,
    Text,
    Empty,
}

impl Kind {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Kind::Number => t(lang, "숫자"),
            Kind::Date => t(lang, "날짜"),
            Kind::Bool => t(lang, "참/거짓"),
            Kind::Text => t(lang, "글"),
            Kind::Empty => t(lang, "빈 열"),
        }
    }
}

/// Whether a column of `filled` cells, `odd` of them no numbers, is a number column all the
/// same: one in twenty, or a single one among eight and more. The report names what it left
/// out (`odd_cells`); a single "미정" made the whole column text, and its sum went unsaid.
fn mostly_numbers(filled: usize, odd: usize) -> bool {
    odd * 20 <= filled || (odd == 1 && filled >= 8)
}

/// A column's kind: every value that is not blank parses as it, but for the few cells a
/// number column may have (`mostly_numbers`).
pub fn kind_of(values: &[&str]) -> Kind {
    let filled: Vec<&str> = values.iter().copied().filter(|v| !blank(v)).collect();
    let odd = filled.iter().filter(|v| number(v).is_none()).count();
    if filled.is_empty() {
        Kind::Empty
    } else if mostly_numbers(filled.len(), odd) {
        Kind::Number
    } else if filled.iter().all(|v| date(v).is_some()) {
        Kind::Date
    } else if filled.iter().all(|v| boolean(v).is_some()) {
        Kind::Bool
    } else {
        Kind::Text
    }
}

/// Summary of a number column.
#[derive(Clone, Debug, PartialEq)]
pub struct NumStats {
    pub n: usize,
    pub sum: f64,
    pub mean: f64,
    pub min: f64,
    pub max: f64,
    pub median: f64,
    /// Sample standard deviation (n − 1); none below two values.
    pub std: Option<f64>,
    pub q1: f64,
    pub q3: f64,
}

pub fn num_stats(values: &[f64]) -> Option<NumStats> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let sum: f64 = sorted.iter().sum();
    let mean = sum / n as f64;
    let std = (n > 1)
        .then(|| (sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt());
    Some(NumStats {
        n,
        sum,
        mean,
        min: sorted[0],
        max: sorted[n - 1],
        median: quantile(&sorted, 0.5),
        std,
        q1: quantile(&sorted, 0.25),
        q3: quantile(&sorted, 0.75),
    })
}

/// Linear interpolation between the closest ranks (what spreadsheets' PERCENTILE does).
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let pos = q * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

/// Pearson's r over the rows where both are numbers; none below three such rows or when
/// either does not vary.
pub fn pearson(pairs: &[(f64, f64)]) -> Option<f64> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f64;
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx == 0.0 || syy == 0.0 {
        return None;
    }
    Some(sxy / (sxx * syy).sqrt())
}

/// A number short enough to read: whole numbers as they are, others to four decimals.
pub fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    if v != 0.0 && v.abs() < 0.001 {
        return format!("{v:.3e}");
    }
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// The line on the cells of number column `name` that are no numbers: how many, which, and
/// whether one of them may be a loss, which the sum lacks then.
fn odd_cells(lang: Lang, name: &str, values: &[&str]) -> Option<String> {
    let odd: Vec<&str> = values
        .iter()
        .copied()
        .filter(|v| !blank(v) && number(v).is_none())
        .collect();
    if odd.is_empty() {
        return None;
    }
    let mut kinds: Vec<String> = Vec::new();
    for v in &odd {
        let shown = short(&cell(v.trim()), 30);
        if !kinds.contains(&shown) {
            kinds.push(shown);
        }
    }
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let mut line = t(
        lang,
        "- {col}: 숫자가 아닌 칸 {n}개({values})는 계산에서 뺐습니다",
    )
    .replace("{n}", &odd.len().to_string())
    .replace("{values}", &crate::state::some_names(&kinds))
    .replace("{col}", &cell(name));
    if odd.iter().any(|v| unsure_sign(v)) {
        line.push_str(" ⚠ ");
        line.push_str(t(
            lang,
            "뺀 칸에 음수일 수 있는 값이 있어 합계가 실제와 다를 수 있습니다",
        ));
    }
    Some(line)
}

/// Finds a column by the name a person typed (case and spaces aside).
fn column(table: &Table, name: &str) -> Option<usize> {
    let want = name.trim().to_lowercase();
    table
        .header
        .iter()
        .position(|h| h.trim().to_lowercase() == want)
}

/// A report section's heading and its table's header row and rule.
fn section(title: &str, columns: &[&str]) -> String {
    format!(
        "\n### {title}\n| {} |\n|{}\n",
        columns.join(" | "),
        "---|".repeat(columns.len())
    )
}

/// The report on one table, in markdown, in the screen's language `lang`.
pub fn report(lang: Lang, table: &Table, spec: &Spec) -> String {
    let totals = total_rows(&table.rows);
    if totals.is_empty() {
        return report_rows(lang, table, spec, &[]);
    }
    let first_words = |r: &Vec<String>| {
        let words = r.iter().find(|c| total_word(c) || group_total_word(c));
        short(words.map_or("", String::as_str), 30)
    };
    let names: Vec<String> = totals
        .iter()
        .map(|&i| first_words(&table.rows[i]))
        .collect();
    let mut left = table.clone();
    let mut i = 0;
    left.rows.retain(|_| {
        i += 1;
        !totals.contains(&(i - 1))
    });
    report_rows(lang, &left, spec, &names)
}

/// `report` on a table whose total rows, `totals` by name, were taken off.
fn report_rows(lang: Lang, table: &Table, spec: &Spec, totals: &[String]) -> String {
    let rows = table.rows.len();
    let mut out = format!(
        "## {}: {}\n{}\n",
        t(lang, "데이터 분석"),
        table.name,
        t(lang, "행 {rows}개 · 열 {cols}개")
            .replace("{rows}", &rows.to_string())
            .replace("{cols}", &table.header.len().to_string())
    );
    if !totals.is_empty() {
        let mut names = totals.to_vec();
        names.dedup();
        let more = names.len() > 5;
        names.truncate(5);
        out.push_str(
            &t(lang, "[합계·평균 행 {n}개는 계산에서 뺐습니다: {names}]")
                .replace("{n}", &totals.len().to_string())
                .replace("{names}", &(names.join(", ") + if more { "…" } else { "" })),
        );
        out.push('\n');
    }
    if table.cut_from > 0 {
        out.push_str(
            &t(
                lang,
                "[칸이 {n}개까지 있는 행이 있어 앞 {m}개만 읽었습니다]",
            )
            .replace("{n}", &table.cut_from.to_string())
            .replace("{m}", &table.header.len().to_string()),
        );
        out.push('\n');
    }
    let mut missing: Vec<String> = Vec::new();
    let picked: Vec<usize> = if spec.columns.is_empty() {
        (0..table.header.len()).collect()
    } else {
        spec.columns
            .iter()
            .filter_map(|c| {
                let at = column(table, c);
                if at.is_none() {
                    missing.push(c.clone());
                }
                at
            })
            .collect()
    };
    let values = |c: usize| -> Vec<&str> { table.rows.iter().map(|r| r[c].as_str()).collect() };
    let kinds: Vec<Kind> = (0..table.header.len())
        .map(|c| kind_of(&values(c)))
        .collect();
    let numbers = |c: usize| -> Vec<Option<f64>> {
        table
            .rows
            .iter()
            .map(|r| if blank(&r[c]) { None } else { number(&r[c]) })
            .collect()
    };
    let blanks = |c: usize| values(c).iter().filter(|v| blank(v)).count();
    let distinct = |c: usize| {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for v in values(c).into_iter().filter(|v| !blank(v)) {
            *seen.entry(v).or_insert(0) += 1;
        }
        seen
    };

    let num_cols: Vec<usize> = picked
        .iter()
        .copied()
        .filter(|c| kinds[*c] == Kind::Number)
        .collect();
    if !num_cols.is_empty() {
        out.push_str(&section(
            t(lang, "숫자 열"),
            &[
                t(lang, "열"),
                t(lang, "값 수"),
                t(lang, "빈 칸"),
                t(lang, "고유"),
                t(lang, "최소"),
                t(lang, "최대"),
                t(lang, "합계"),
                t(lang, "평균"),
                t(lang, "중앙값"),
                t(lang, "표준편차"),
            ],
        ));
        for &c in &num_cols {
            let vals: Vec<f64> = numbers(c).into_iter().flatten().collect();
            let Some(s) = num_stats(&vals) else { continue };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                cell(&table.header[c]),
                s.n,
                blanks(c),
                distinct(c).len(),
                fmt_num(s.min),
                fmt_num(s.max),
                fmt_num(s.sum),
                fmt_num(s.mean),
                fmt_num(s.median),
                s.std.map_or("-".to_string(), fmt_num),
            ));
        }
        let left: Vec<String> = num_cols
            .iter()
            .filter_map(|&c| odd_cells(lang, &table.header[c], &values(c)))
            .collect();
        if !left.is_empty() {
            out.push_str(&format!("\n{}\n", left.join("\n")));
        }
    }
    let date_cols: Vec<usize> = picked
        .iter()
        .copied()
        .filter(|c| kinds[*c] == Kind::Date)
        .collect();
    if !date_cols.is_empty() {
        out.push_str(&section(
            t(lang, "날짜 열"),
            &[
                t(lang, "열"),
                t(lang, "값 수"),
                t(lang, "빈 칸"),
                t(lang, "처음"),
                t(lang, "마지막"),
                t(lang, "기간(일)"),
            ],
        ));
        for &c in &date_cols {
            let days: Vec<NaiveDate> = values(c).into_iter().filter_map(date).collect();
            let (Some(first), Some(last)) = (days.iter().min(), days.iter().max()) else {
                continue;
            };
            out.push_str(&format!(
                "| {} | {} | {} | {first} | {last} | {} |\n",
                cell(&table.header[c]),
                days.len(),
                blanks(c),
                (*last - *first).num_days()
            ));
        }
    }
    let text_cols: Vec<usize> = picked
        .iter()
        .copied()
        .filter(|c| matches!(kinds[*c], Kind::Text | Kind::Bool | Kind::Empty))
        .collect();
    if !text_cols.is_empty() {
        out.push_str(&section(
            t(lang, "글·분류 열"),
            &[
                t(lang, "열"),
                t(lang, "종류"),
                t(lang, "값 수"),
                t(lang, "빈 칸"),
                t(lang, "고유"),
                t(lang, "많이 나온 값"),
            ],
        ));
        for &c in &text_cols {
            let seen = distinct(c);
            let filled: usize = seen.values().sum();
            let mut top: Vec<(&str, usize)> = seen.iter().map(|(k, v)| (*k, *v)).collect();
            top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let common = if !seen.is_empty() && seen.len() == filled && filled > 1 {
                t(lang, "모두 다름 (식별자일 수 있음)").to_string()
            } else {
                top.iter()
                    .take(5)
                    .map(|(v, n)| format!("{} ({n})", short(v, 30)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            out.push_str(&format!(
                "| {} | {} | {filled} | {} | {} | {} |\n",
                cell(&table.header[c]),
                kinds[c].label(lang),
                blanks(c),
                seen.len(),
                cell(&common)
            ));
        }
    }

    // Outliers: outside 1.5 × the interquartile range.
    let mut outliers: Vec<String> = Vec::new();
    for &c in &num_cols {
        let vals: Vec<f64> = numbers(c).into_iter().flatten().collect();
        let Some(s) = num_stats(&vals) else { continue };
        let iqr = s.q3 - s.q1;
        if vals.len() < 4 || iqr == 0.0 {
            continue;
        }
        let (lo, hi) = (s.q1 - 1.5 * iqr, s.q3 + 1.5 * iqr);
        let count = vals.iter().filter(|v| **v < lo || **v > hi).count();
        if count > 0 {
            outliers.push(
                t(lang, "- {col}: {count}개 ({lo} 미만 또는 {hi} 초과)")
                    .replace("{count}", &count.to_string())
                    .replace("{lo}", &fmt_num(lo))
                    .replace("{hi}", &fmt_num(hi))
                    .replace("{col}", &table.header[c]),
            );
        }
    }
    if !outliers.is_empty() {
        out.push_str(&format!(
            "\n### {}\n",
            t(lang, "이상치 (사분위 범위 1.5배 밖)")
        ));
        out.push_str(&outliers.join("\n"));
        out.push('\n');
    }

    // Correlations between number columns, strongest first.
    if num_cols.len() >= 2 {
        let cols: Vec<Vec<Option<f64>>> = num_cols.iter().map(|c| numbers(*c)).collect();
        let mut pairs: Vec<(f64, String)> = Vec::new();
        for i in 0..num_cols.len() {
            for j in i + 1..num_cols.len() {
                let both: Vec<(f64, f64)> = cols[i]
                    .iter()
                    .zip(&cols[j])
                    .filter_map(|(a, b)| Some(((*a)?, (*b)?)))
                    .collect();
                if let Some(r) = pearson(&both) {
                    pairs.push((
                        r,
                        format!(
                            "- {} ↔ {}: r = {:.3} (n={})",
                            table.header[num_cols[i]],
                            table.header[num_cols[j]],
                            r,
                            both.len()
                        ),
                    ));
                }
            }
        }
        if !pairs.is_empty() {
            pairs.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
            out.push_str(&format!("\n### {}\n", t(lang, "상관 (피어슨 r, 강한 순)")));
            for (_, line) in pairs.iter().take(MAX_CORRELATIONS) {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str(&format!(
                "{}\n",
                t(
                    lang,
                    "(상관은 원인이 아닙니다. 행이 적거나 열이 많으면 우연히 높게 나올 수 있습니다)",
                )
            ));
        }
    }

    for name in &spec.group_by {
        let Some(g) = column(table, name) else {
            missing.push(name.clone());
            continue;
        };
        out.push_str(&group_report(lang, table, g, &kinds, &numbers));
    }
    if !missing.is_empty() {
        out.push_str(&format!(
            "\n{}\n",
            t(lang, "[없는 열: {missing}] (있는 열: {have})")
                .replace("{have}", &table.header.join(", "))
                .replace("{missing}", &missing.join(", "))
        ));
    }

    // A few rows, to see what the data looks like.
    let cols = table.header.len().min(SAMPLE_COLS);
    out.push_str(&format!(
        "\n### {}\n|",
        t(lang, "앞 {n}행").replace("{n}", &rows.min(SAMPLE_ROWS).to_string())
    ));
    for h in &table.header[..cols] {
        out.push_str(&format!(" {} |", cell(&short(h, SAMPLE_CELL))));
    }
    out.push_str(&format!("\n|{}\n", "---|".repeat(cols)));
    for r in table.rows.iter().take(SAMPLE_ROWS) {
        out.push('|');
        for v in &r[..cols] {
            out.push_str(&format!(" {} |", cell(&short(v, SAMPLE_CELL))));
        }
        out.push('\n');
    }
    if table.header.len() > cols {
        out.push_str(&format!(
            "{}\n",
            t(lang, "(열 {total}개 중 앞 {cols}개만 보임)")
                .replace("{total}", &table.header.len().to_string())
                .replace("{cols}", &cols.to_string())
        ));
    }
    out
}

/// Rows, and the sum and mean of each number column, per value of column `g`; the
/// biggest groups first.
fn group_report(
    lang: Lang,
    table: &Table,
    g: usize,
    kinds: &[Kind],
    numbers: &dyn Fn(usize) -> Vec<Option<f64>>,
) -> String {
    let num_cols: Vec<usize> = (0..table.header.len())
        .filter(|c| *c != g && kinds[*c] == Kind::Number)
        .collect();
    let cols: Vec<Vec<Option<f64>>> = num_cols.iter().map(|c| numbers(*c)).collect();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (i, r) in table.rows.iter().enumerate() {
        let key = if blank(&r[g]) {
            t(lang, "(빈 칸)").to_string()
        } else {
            r[g].clone()
        };
        let at = *index.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.push(i);
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let mut out = format!(
        "\n### {}\n| {} | {} |",
        t(lang, "묶음: {col} (묶음 {n}개)")
            .replace("{n}", &groups.len().to_string())
            .replace("{col}", &table.header[g]),
        cell(&table.header[g]),
        t(lang, "행")
    );
    for c in &num_cols {
        let h = cell(&table.header[*c]);
        out.push_str(&format!(
            " {} | {} |",
            t(lang, "{h} 합계").replace("{h}", &h),
            t(lang, "{h} 평균").replace("{h}", &h)
        ));
    }
    out.push_str(&format!(
        "\n|---|---|{}\n",
        "---|---|".repeat(num_cols.len())
    ));
    for (key, members) in groups.iter().take(MAX_GROUPS) {
        out.push_str(&format!(
            "| {} | {} |",
            cell(&short(key, SAMPLE_CELL)),
            members.len()
        ));
        for col in &cols {
            let vals: Vec<f64> = members.iter().filter_map(|i| col[*i]).collect();
            if vals.is_empty() {
                out.push_str(" - | - |");
            } else {
                let sum: f64 = vals.iter().sum();
                out.push_str(&format!(
                    " {} | {} |",
                    fmt_num(sum),
                    fmt_num(sum / vals.len() as f64)
                ));
            }
        }
        out.push('\n');
    }
    if groups.len() > MAX_GROUPS {
        out.push_str(&format!(
            "{}\n",
            t(lang, "(묶음 {n}개 중 행이 많은 {max}개만 보임)")
                .replace("{n}", &groups.len().to_string())
                .replace("{max}", &MAX_GROUPS.to_string())
        ));
    }
    out
}

#[cfg(test)]
mod tests {

    /// One cell that is no number made the column text: no sum, no mean, and nothing said.
    #[test]
    fn a_number_column_keeps_its_sum_past_a_stray_cell() {
        let table = |cells: &[&str]| Table {
            name: "t".to_string(),
            header: vec!["월".to_string(), "매출".to_string()],
            rows: cells
                .iter()
                .enumerate()
                .map(|(i, c)| vec![format!("m{i}"), c.to_string()])
                .collect(),
            cut_from: 0,
        };
        let mut cells = vec!["100"; 39];
        cells.push("미정");
        let made = report(Lang::Ko, &table(&cells), &Spec::default());
        assert!(
            made.contains("| 매출 | 39 | 0 |") && made.contains("| 3900 |"),
            "{made}"
        );
        assert!(
            made.contains("- 매출: 숫자가 아닌 칸 1개(미정)는 계산에서 뺐습니다"),
            "{made}"
        );
        assert!(!made.contains("음수"), "{made}");
        // A cell that may be a loss is said to be missing from the sum.
        cells[39] = "▲500";
        let made = report(Lang::Ko, &table(&cells), &Spec::default());
        assert!(
            made.contains("(▲500)") && made.contains("음수일 수 있는"),
            "{made}"
        );
        // Nothing left out, nothing said.
        cells[39] = "100원";
        let made = report(Lang::Ko, &table(&cells), &Spec::default());
        assert!(!made.contains("숫자가 아닌 칸"), "{made}");
        // Few cells, or many that are none: text as before.
        let kinds = |cells: &[&str]| kind_of(cells);
        assert_eq!(kinds(&["1", "2", "3", "미정"]), Kind::Text);
        assert_eq!(
            kinds(&["1", "2", "3", "4", "5", "6", "7", "미정"]),
            Kind::Number
        );
        let mut half = vec!["1"; 20];
        half.extend(["가", "나"]);
        assert_eq!(kinds(&half), Kind::Text, "two in 22");
        assert_eq!(kinds(&["", "-"]), Kind::Empty);
    }

    /// A correlation is shown with what it does not say.
    #[test]
    fn a_correlation_is_said_to_be_no_cause() {
        let rows = (1..=6)
            .map(|i| vec![i.to_string(), (i * 2).to_string()])
            .collect();
        let table = Table {
            name: "t".to_string(),
            header: vec!["a".to_string(), "b".to_string()],
            rows,
            cut_from: 0,
        };
        let made = report(Lang::Ko, &table, &Spec::default());
        assert!(
            made.contains("r = 1.000") && made.contains("상관은 원인이 아닙니다"),
            "{made}"
        );
    }
    /// F2: a workbook read only in part: the line saying so was a row of its last sheet (a
    /// row more, a column read as text), and the figures read as the whole workbook's.
    #[test]
    fn a_workbook_read_in_part_is_analysed_as_such() {
        let notice = crate::attach::cut_notice();
        let text = format!("[시트 S]\n이름\t금액\na\t1\nb\t2\n\n{notice}\n");
        let out = super::analyze(
            crate::i18n::Lang::Ko,
            "",
            &[],
            &[crate::exec::InputDoc {
                title: "big.xlsx".to_string(),
                text,
            }],
        )
        .unwrap();
        assert!(
            out.contains(&format!("행 2개 · 열 2개\n{notice}\n")),
            "{out}"
        );
        // A whole one says nothing of the kind.
        let whole = super::analyze(
            crate::i18n::Lang::Ko,
            "",
            &[],
            &[crate::exec::InputDoc {
                title: "small.xlsx".to_string(),
                text: "[시트 S]\n이름\t금액\na\t1\nb\t2\n".to_string(),
            }],
        )
        .unwrap();
        assert!(!whole.contains(&notice), "{whole}");
    }

    use super::*;

    const SALES: &str = "지역,제품,매출,수량,날짜\n서울,A,\"1,200\",3,2026-01-02\n부산,B,800,2,2026-01-05\n서울,B,1000,,2026-02-01\n대구,A,N/A,1,2026/02/10\n서울,A,5000,10,2026-03-01\n";

    fn table(text: &str) -> Table {
        tables_from_text(Lang::Ko, "t", text, false).remove(0)
    }

    /// A4: one long line does not make every row that long.
    #[test]
    fn one_wide_line_does_not_widen_the_table() {
        let mut text = "[시트 1]\n이름\t값\n".to_string();
        for i in 0..30_000 {
            let line = if i == 7 {
                "x\t".repeat(500) + "끝"
            } else {
                format!("a{i}\t{i}")
            };
            text.push_str(&line);
            text.push('\n');
        }
        let t = table(&text);
        assert_eq!((t.header.len(), t.rows.len(), t.cut_from), (2, 30_000, 501));
        assert!(t.rows.iter().all(|r| r.len() == 2));
        let r = report(Lang::Ko, &t, &Spec::default());
        assert!(r.contains("501"), "not told: {}", &r[..200.min(r.len())]);
        // A small one is filled up as before.
        let t = table("[시트 1]\na\tb\n1\t2\t3\n4\n");
        assert_eq!((t.header.len(), t.cut_from), (3, 0));
        // Objects that share no key are a table as wide as they are many.
        let rows: Vec<String> = (0..5_000).map(|i| format!(r#"{{"k{i}":{i}}}"#)).collect();
        let t = table(&format!("[{}]", rows.join(",")));
        assert_eq!(t.cut_from, 5_000);
        assert!(
            t.header.len() * t.rows.len() <= FILL_MAX,
            "{}",
            t.header.len()
        );
    }

    #[test]
    fn csv_with_quotes_blanks_and_thousands() {
        let t = table(SALES);
        assert_eq!(t.header, ["지역", "제품", "매출", "수량", "날짜"]);
        assert_eq!(t.rows.len(), 5);
        assert_eq!(t.rows[0][2], "1,200", "a quoted comma stays in the cell");
        let col = |c: usize| t.rows.iter().map(|r| r[c].as_str()).collect::<Vec<_>>();
        assert_eq!(kind_of(&col(2)), Kind::Number, "N/A is blank");
        assert_eq!(kind_of(&col(3)), Kind::Number);
        assert_eq!(kind_of(&col(4)), Kind::Date);
        assert_eq!(kind_of(&col(0)), Kind::Text);
    }

    /// What names something is not added up, yet goes by its number in a sorted column; and
    /// what is a telephone number is told from an amount.
    #[test]
    fn codes_sort_by_their_number_and_calls_are_no_amounts() {
        let mut cells = [
            "가",
            "12",
            "007",
            "0100",
            "7",
            "₩50",
            "1234567890123456782",
            "1234567890123456781",
            "나",
            "+821012345678",
        ];
        cells.sort_by(|a, b| by_value(a, b).unwrap_or_else(|| a.cmp(b)));
        assert_eq!(
            cells,
            [
                "007",
                "7",
                "12",
                "₩50",
                "0100",
                "1234567890123456781",
                "1234567890123456782",
                "+821012345678",
                "가",
                "나",
            ]
        );
        assert_eq!(number("007"), None);
        for call in [
            "+821012345678",
            "+82212345000",
            "+821012345000",
            "+15005550000",
        ] {
            assert!(dialled(call), "{call}");
        }
        for amount in [
            "+15000000",
            "+15000000000",
            "+1500000000",
            "821012345678",
            "+0123456789",
        ] {
            assert!(!dialled(amount), "{amount}");
        }
    }

    /// Two blank rows part tables where a header comes next, not before any row: one of the
    /// same table with numbers one after another began a table of its own (12-24).
    #[test]
    fn a_gap_in_a_table_does_not_part_it() {
        let count = |text: &str| tables_of(&crate::node::parse_delimited(text, ',')).len();
        let head = "이름,수량,단가\n사과,1,20\n배,3,40\n\n\n";
        assert_eq!(count(&format!("{head}감,5,6\n귤,7,8\n")), 1);
        assert_eq!(count(&format!("{head}합계,8\n평균,2,30\n")), 1);
        assert_eq!(count(&format!("{head}구분,2025,2026\n서울,1,2\n")), 2);
        assert_eq!(count(&format!("{head}월,1,2,3\n서울,4,5,6\n")), 2);
        assert_eq!(count(&format!("{head}지역,매출,비용\n서울,10,5\n")), 2);
    }

    #[test]
    fn the_report_holds_exact_numbers() {
        let r = report(Lang::Ko, &table(SALES), &Spec::default());
        // 매출: 1200 + 800 + 1000 + 5000 = 8000 over 4 values; N/A is a blank.
        assert!(
            r.contains("| 매출 | 4 | 1 | 4 | 800 | 5000 | 8000 | 2000 | 1100 |"),
            "{r}"
        );
        // 수량: 3, 2, 1, 10 → median 2.5, one blank.
        assert!(
            r.contains("| 수량 | 4 | 1 | 4 | 1 | 10 | 16 | 4 | 2.5 |"),
            "{r}"
        );
        assert!(
            r.contains("| 날짜 | 5 | 0 | 2026-01-02 | 2026-03-01 | 58 |"),
            "{r}"
        );
        assert!(r.contains("서울 (3)"), "{r}");
        assert!(r.contains("매출 ↔ 수량: r = "), "{r}");
        assert!(r.contains("행 5개 · 열 5개"), "{r}");
    }

    #[test]
    fn group_totals_and_missing_columns() {
        let spec = Spec::parse("묶기: 지역\n열: 매출, 없는열\n이건 질문입니다");
        assert_eq!(spec.group_by, ["지역"]);
        assert_eq!(spec.columns, ["매출", "없는열"]);
        let r = report(Lang::Ko, &table(SALES), &spec);
        assert!(r.contains("### 묶음: 지역 (묶음 3개)"), "{r}");
        // 서울: 매출 1200 + 1000 + 5000 = 7200, mean 2400; 수량 3 + 10 = 13 over 2.
        assert!(r.contains("| 서울 | 3 | 7200 | 2400 | 13 | 6.5 |"), "{r}");
        assert!(r.contains("| 대구 | 1 | - | - | 1 | 1 |"), "{r}");
        assert!(r.contains("[없는 열: 없는열]"), "{r}");
        assert!(
            !r.contains("| 수량 | 4 |"),
            "only the asked columns are profiled"
        );
    }

    #[test]
    fn stats_match_spreadsheet_formulas() {
        let s = num_stats(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]).unwrap();
        assert_eq!(s.mean, 5.0);
        assert_eq!(s.median, 4.5);
        // STDEV.S of the same values.
        assert!((s.std.unwrap() - 2.138_089_935).abs() < 1e-9);
        assert_eq!((s.q1, s.q3), (4.0, 5.5));
        assert!(num_stats(&[]).is_none());
        assert_eq!(num_stats(&[3.0]).unwrap().std, None);
        let r = pearson(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]).unwrap();
        assert!((r - 1.0).abs() < 1e-12);
        assert!(pearson(&[(1.0, 1.0), (2.0, 1.0), (3.0, 1.0)]).is_none());
    }

    #[test]
    fn numbers_and_dates_as_people_write_them() {
        assert_eq!(number("₩3,000"), Some(3000.0));
        assert_eq!(number("12%"), Some(12.0));
        assert_eq!(number("5원"), Some(5.0));
        assert_eq!(number("-1,234.5"), Some(-1234.5));
        assert_eq!(number("1,2"), None, "not a thousands group");
        assert_eq!(number("inf"), None);
        assert_eq!(number("12a"), None);
        assert_eq!(date("2026.11.14"), NaiveDate::from_ymd_opt(2026, 11, 14));
        assert_eq!(
            date("2026-11-14T09:30:00"),
            NaiveDate::from_ymd_opt(2026, 11, 14)
        );
        assert_eq!(date("14/11/2026"), None);
        assert_eq!(fmt_num(2.5), "2.5");
        assert_eq!(fmt_num(1.0 / 3.0), "0.3333");
        assert_eq!(fmt_num(-7.0), "-7");
    }

    #[test]
    fn json_markdown_tsv_and_sheets() {
        let j = table(r#"[{"a": 1, "b": "x"}, {"a": 2, "c": null}]"#);
        assert_eq!(j.header, ["a", "b", "c"]);
        assert_eq!(j.rows, [vec!["1", "x", ""], vec!["2", "", ""]]);
        let l = table("{\"a\": 1}\n{\"a\": 3, \"b\": true}\n");
        assert_eq!(l.header, ["a", "b"]);
        assert_eq!(l.rows[1], ["3", "true"]);
        let arrays = table(r#"[["x", "y"], [1, 2]]"#);
        assert_eq!(arrays.header, ["x", "y"]);
        let md =
            table("요약입니다.\n\n| 이름 | 점수 |\n|---|:---:|\n| 가 | 90 |\n| 나 | 80 |\n\n끝");
        assert_eq!(md.header, ["이름", "점수"]);
        assert_eq!(md.rows.len(), 2);
        let tsv = table("a\tb\n1\t2\n");
        assert_eq!(tsv.header, ["a", "b"]);
        let book = tables_from_text(
            Lang::Ko,
            "b.xlsx",
            "[시트 매출]\n월\t금액\n1\t10\n\n[시트 비용]\n월\t금액\n1\t3\n",
            false,
        );
        assert_eq!(book.len(), 2);
        assert_eq!(book[1].name, "b.xlsx · 비용");
        assert_eq!(book[1].rows, [vec!["1", "3"]]);
        // A last column mostly empty (its empty cells left off), and a cell that starts
        // with a quote: still the sheet, a row a line.
        let notes = tables_from_text(
            Lang::Ko,
            "c.xlsx",
            "[시트 목록]\n이름\t금액\t비고\n가\t1\n나\t2\n다\t3\t급함\n\"따옴표\t4\n",
            false,
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].header, ["이름", "금액", "비고"]);
        assert_eq!(notes[0].rows.len(), 4, "{:?}", notes[0].rows);
        assert_eq!(notes[0].rows[3][0], "\"따옴표");
    }

    #[test]
    fn prose_from_another_node_is_no_table() {
        let prose = "오늘 회의에서는 예산을 정했습니다.\n다음 주에 다시 봅니다.";
        assert!(tables_from_text(Lang::Ko, "요약", prose, true).is_empty());
        // A sentence with commas is not a table either: its lines disagree on width.
        let commas = "가, 나, 다를 샀습니다\n그리고 집에 갔습니다\n끝, 정말 끝\n또 한 줄\n";
        assert!(tables_from_text(Lang::Ko, "글", commas, true).is_empty());
        let err = analyze(
            Lang::Ko,
            "",
            &[],
            &[InputDoc {
                title: "요약".into(),
                text: prose.into(),
            }],
        )
        .unwrap_err();
        assert!(err.contains("분석할 표가 없습니다"), "{err}");
    }

    #[test]
    fn headers_are_named_and_rows_padded() {
        // Two rows of another width among ten: still a table.
        let mut text = "a,,a\n1,2\n3,4,5,6\n".to_string();
        text.push_str(&"7,8,9\n".repeat(8));
        let t = table(&text);
        assert_eq!(t.header, ["a", "열2", "a (2)", "열4"]);
        assert_eq!(t.rows[0], ["1", "2", "", ""]);
        assert_eq!(t.rows.len(), 10);
    }

    #[test]
    fn files_are_read_and_unreadable_ones_named() {
        let dir = std::env::temp_dir().join(format!("dataprof-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("판매.csv");
        std::fs::write(&csv, SALES).unwrap();
        let files = vec![
            csv.to_string_lossy().into_owned(),
            dir.join("없음.csv").to_string_lossy().into_owned(),
        ];
        let out = analyze(Lang::Ko, "묶기: 제품", &files, &[]).unwrap();
        assert!(
            out.starts_with("[읽지 못한 파일]\n- 없음.csv: 파일을 찾지 못했습니다"),
            "{out}"
        );
        assert!(out.contains("## 데이터 분석: 판매.csv"), "{out}");
        assert!(out.contains("### 묶음: 제품 (묶음 2개)"), "{out}");
        // An input that holds a table is analyzed too, under its title.
        let out = analyze(
            Lang::Ko,
            "",
            &[],
            &[InputDoc {
                title: "표".into(),
                text: "| x | y |\n|---|---|\n| 1 | 2 |\n".into(),
            }],
        )
        .unwrap();
        assert!(out.contains("## 데이터 분석: 표"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// I7: the report is in the screen's language, every heading, column name and note
    /// (it was Korean whatever the screen); the numbers and the data's own words stay.
    #[test]
    fn the_report_follows_the_screen_language() {
        let dir = std::env::temp_dir().join(format!("dataprof-en-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("sales.csv");
        let text = "region,item,amount,qty,day,flag,\nN,A,\"1,200\",3,2026-01-02,true,\nS,B,800,2,2026-01-05,false,\nN,B,1000,,2026-02-01,true,\nE,A,N/A,1,2026/02/10,true,\nN,A,5000,10,2026-03-01,false,\nN,A,10,1,2026-03-02,true,\nN,A,12,1,2026-03-03,true,\nN,A,11,1,2026-03-04,true,\n";
        std::fs::write(&csv, text).unwrap();
        let files = vec![
            csv.to_string_lossy().into_owned(),
            dir.join("gone.csv").to_string_lossy().into_owned(),
        ];
        let has_korean = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        let en = analyze(
            Lang::En,
            "group: region\ncolumns: amount, qty, day, region, flag, nope",
            &files,
            &[],
        )
        .unwrap();
        for want in [
            "[Files not read]\n- gone.csv: File not found (",
            "## Data analysis: sales.csv\n8 rows · 7 columns\n",
            "| Column | Count | Blank | Unique | Min | Max | Sum | Mean | Median | Std dev |",
            "| Column | Count | Blank | First | Last | Span (days) |",
            "| Column | Kind | Count | Blank | Unique | Most common values |",
            "| flag | True/false |",
            "| region | Text |",
            "### Outliers (outside 1.5 × the interquartile range)\n- amount: ",
            "### Groups by region (3 groups)\n| region | Rows | amount sum | amount mean |",
            "[Column not found: nope] (available: region, item, amount, qty, day, flag, Column 7)",
            "### First 5 rows\n",
        ] {
            assert!(en.contains(want), "{want:?} not in:\n{en}");
        }
        // The system's own words for the missing file may be Korean on this PC: the
        // report after the note is checked.
        let (_, reports) = en.split_once("\n\n").unwrap();
        assert!(!has_korean(reports), "{reports}");
        // Another language uses its own words; Korean stays as it was.
        let ja = analyze(Lang::Ja, "", &files[..1], &[]).unwrap();
        assert!(ja.starts_with(&format!("## {}: sales.csv", t(Lang::Ja, "데이터 분석"))));
        assert!(!has_korean(&ja), "{ja}");
        let ko = analyze(Lang::Ko, "", &files[..1], &[]).unwrap();
        assert!(
            ko.contains("행 8개 · 열 7개") && ko.contains("| 열 | 값 수 | 빈 칸 |"),
            "{ko}"
        );
        let none = analyze(Lang::En, "", &[], &[]).unwrap_err();
        assert!(none.starts_with("No table to analyze."), "{none}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outliers_beyond_the_interquartile_range() {
        let mut text = "v\n".to_string();
        for v in [10, 11, 12, 13, 12, 11, 10, 500] {
            text.push_str(&format!("{v}\n"));
        }
        let r = report(Lang::Ko, &table(&text), &Spec::default());
        assert!(r.contains("- v: 1개"), "{r}");
    }

    /// K10 (2026-11-25 evening): pandas `orient="split"` keeps its header and every row,
    /// and an answer from "[1]" to "[2]" still gives its table.
    #[test]
    fn split_json_and_bracketed_answers_read_as_tables() {
        let split =
            r#"{"columns":["도시","가격"],"index":[0,1],"data":[["서울",1200],["부산",900]]}"#;
        let t = table(split);
        assert_eq!(t.header, vec!["도시".to_string(), "가격".to_string()]);
        assert_eq!(t.rows.len(), 2, "{:?}", t.rows);
        let answer = "[1] 표입니다\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n출처 [2]";
        assert_eq!(table(answer).rows.len(), 1);
    }
}
