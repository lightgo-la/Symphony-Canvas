//! Evaluation suites: run the canvas once per row of a dataset and grade what one node
//! answered, then compare with the suite's previous run row by row.
//!
//! A row's columns become run variables (`{{var.column}}`), and checks may name them as
//! `{{column}}` (for example "contains {{expected}}"). Grading is deterministic: contains,
//! does not contain, regex, equals, valid JSON, at most N characters, did not fail. A judge
//! node in the canvas grades by meaning; its verdict reaches the graded node like any
//! other output. Results are kept next to the save file per document and suite.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Rows read from a dataset at most.
pub const MAX_ROWS: usize = 500;
/// Output kept per row in a result.
const KEEP_CHARS: usize = 600;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Suite {
    pub name: String,
    /// CSV (first line names the columns) or JSONL (one object per line).
    #[serde(default)]
    pub dataset: String,
    /// The node whose answer is graded (None: the last node of the run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<usize>,
    #[serde(default)]
    pub checks: Vec<Check>,
    /// Its rows really send and save. Off, a node that would hands on what it would have
    /// sent or saved: a suite of 200 rows sent 200 messages, and nothing said it would
    /// (12-24, A5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acts: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    #[default]
    Contains,
    NotContains,
    Regex,
    Equals,
    Json,
    MaxChars,
    NoError,
}

impl CheckKind {
    pub const ALL: [CheckKind; 7] = [
        CheckKind::Contains,
        CheckKind::NotContains,
        CheckKind::Regex,
        CheckKind::Equals,
        CheckKind::Json,
        CheckKind::MaxChars,
        CheckKind::NoError,
    ];

    /// Korean label (wrap with t()).
    pub fn label(&self) -> &'static str {
        match self {
            CheckKind::Contains => "포함",
            CheckKind::NotContains => "포함하지 않음",
            CheckKind::Regex => "정규식",
            CheckKind::Equals => "같음",
            CheckKind::Json => "올바른 JSON",
            CheckKind::MaxChars => "최대 글자 수",
            CheckKind::NoError => "실패하지 않음",
        }
    }

    pub fn takes_value(&self) -> bool {
        !matches!(self, CheckKind::Json | CheckKind::NoError)
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedCheck", into = "SavedCheck")]
pub struct Check {
    pub kind: CheckKind,
    pub value: String,
    /// The kind a newer build saved, which this one cannot check. It fails its rows (read
    /// as another kind it would pass or fail them for nothing) and goes back into the file
    /// under its own name; one such check failed the whole document (12-24, A3).
    pub unknown: Option<String>,
}

/// A check as the file has it.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedCheck {
    #[serde(default)]
    kind: serde_json::Value,
    #[serde(default)]
    value: String,
}

impl From<SavedCheck> for Check {
    fn from(saved: SavedCheck) -> Self {
        let (kind, unknown) = match serde_json::from_value::<CheckKind>(saved.kind.clone()) {
            Ok(kind) => (kind, None),
            Err(_) => {
                let name = match saved.kind {
                    serde_json::Value::String(name) => name,
                    other => other.to_string(),
                };
                (CheckKind::default(), Some(name))
            }
        };
        Check {
            kind,
            value: saved.value,
            unknown,
        }
    }
}

impl From<Check> for SavedCheck {
    fn from(check: Check) -> Self {
        SavedCheck {
            kind: match check.unknown {
                Some(name) => name.into(),
                None => serde_json::to_value(check.kind).unwrap_or_default(),
            },
            value: check.value,
        }
    }
}

pub type Row = BTreeMap<String, String>;

/// A dataset's rows (at most `MAX_ROWS`) and how many it had.
pub struct Loaded {
    pub rows: Vec<Row>,
    pub total: usize,
}

/// Reads a dataset: CSV with a header line, or JSONL objects.
pub fn load_rows(path: &str) -> Result<Loaded, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("데이터셋 파일을 고르세요".to_string());
    }
    // Decoded like an attachment: a CSV saved by Excel (CP949) or Notepad (UTF-16) was
    // refused as "not UTF-8".
    let bytes = std::fs::read(path).map_err(|e| format!("데이터셋을 읽지 못했습니다: {e}"))?;
    let text = crate::attach::decode(&bytes)?;
    let text = text.trim_start_matches('\u{feff}');
    let jsonl = Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
    let rows = if jsonl {
        jsonl_rows(text)?
    } else {
        csv_rows(text)?
    };
    if rows.is_empty() {
        return Err("데이터셋에 행이 없습니다".to_string());
    }
    let total = rows.len();
    Ok(Loaded {
        rows: rows.into_iter().take(MAX_ROWS).collect(),
        total,
    })
}

fn jsonl_rows(text: &str) -> Result<Vec<Row>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            let v: serde_json::Value = serde_json::from_str(l)
                .map_err(|e| format!("{}번째 줄이 JSON이 아닙니다: {e}", i + 1))?;
            let obj = v
                .as_object()
                .ok_or_else(|| format!("{}번째 줄이 객체가 아닙니다", i + 1))?;
            Ok(obj
                .iter()
                .map(|(k, v)| {
                    let s = v
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string());
                    (k.clone(), s)
                })
                .collect())
        })
        .collect()
}

/// CSV fields: commas, double quotes around fields, `""` for a quote, newlines in quotes.
fn csv_records(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut rec = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => rec.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                rec.push(std::mem::take(&mut field));
                out.push(std::mem::take(&mut rec));
            }
            (false, c) => field.push(c),
        }
    }
    if !field.is_empty() || !rec.is_empty() {
        rec.push(field);
        out.push(rec);
    }
    out.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    out
}

fn csv_rows(text: &str) -> Result<Vec<Row>, String> {
    let mut recs = csv_records(text).into_iter();
    let head: Vec<String> = recs
        .next()
        .ok_or("데이터셋이 비어 있습니다")?
        .into_iter()
        .map(|h| h.trim().to_string())
        .collect();
    Ok(recs
        .map(|r| {
            head.iter()
                .cloned()
                .zip(r.into_iter().chain(std::iter::repeat(String::new())))
                .collect()
        })
        .collect())
}

/// A row's columns as run variables (columns that cannot be variable names are left out).
pub fn row_vars(row: &Row) -> Vec<crate::store::RunVar> {
    row.iter()
        .filter(|(k, _)| crate::runctl::valid_var_name(k))
        .map(|(k, v)| crate::store::RunVar {
            name: k.clone(),
            value: v.clone(),
        })
        .collect()
}

/// `{{column}}` filled from the row.
fn fill(value: &str, row: &Row) -> String {
    let mut out = value.to_string();
    for (k, v) in row {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// Said of a check whose value was empty.
const EMPTY_VALUE: &str = "(검사 값이 비었습니다)";

/// Said of a check only a newer build knows, before its name.
const UNKNOWN_CHECK: &str = "이 버전이 모르는 검사:";

/// A failed check as `grade` wrote it (kept in Korean in the run's record), in `lang`.
pub fn fail_text(lang: crate::i18n::Lang, fail: &str) -> String {
    if let Some(name) = fail.strip_prefix(UNKNOWN_CHECK) {
        return format!("{}{name}", crate::i18n::t(lang, UNKNOWN_CHECK));
    }
    let mut kinds = CheckKind::ALL.to_vec();
    // "포함하지 않음" before "포함", which starts it.
    kinds.sort_by_key(|k| std::cmp::Reverse(k.label().len()));
    let Some((label, rest)) = kinds
        .iter()
        .find_map(|k| fail.strip_prefix(k.label()).map(|rest| (k.label(), rest)))
    else {
        return fail.to_string();
    };
    let rest = match rest.strip_suffix(EMPTY_VALUE) {
        Some(head) => format!("{head}{}", crate::i18n::t(lang, EMPTY_VALUE)),
        None => rest.to_string(),
    };
    format!("{}{rest}", crate::i18n::t(lang, label))
}

/// The checks a row failed, described (empty: it passed). With no checks, a row passes
/// when the graded node did not fail.
pub fn grade(output: &str, failed: bool, row: &Row, checks: &[Check]) -> Vec<String> {
    let default = [Check {
        kind: CheckKind::NoError,
        ..Check::default()
    }];
    let checks = if checks.is_empty() {
        &default[..]
    } else {
        checks
    };
    let mut fails = Vec::new();
    for c in checks {
        if let Some(name) = &c.unknown {
            fails.push(format!("{UNKNOWN_CHECK} {name}"));
            continue;
        }
        let want = fill(&c.value, row);
        // An empty value (a blank cell, or nothing typed) checks nothing: "contains ''"
        // passed every answer and "does not contain ''" failed every one. An empty pattern
        // matches every answer too.
        if matches!(
            c.kind,
            CheckKind::Contains | CheckKind::NotContains | CheckKind::Regex
        ) && want.trim().is_empty()
        {
            fails.push(format!("{} {EMPTY_VALUE}", c.kind.label()));
            continue;
        }
        let ok = match c.kind {
            CheckKind::NoError => !failed,
            _ if failed => false,
            CheckKind::Contains => output.contains(want.trim()),
            CheckKind::NotContains => !output.contains(want.trim()),
            CheckKind::Equals => output.trim() == want.trim(),
            CheckKind::Regex => match regex::Regex::new(&want) {
                Ok(re) => re.is_match(output),
                Err(_) => false,
            },
            CheckKind::Json => serde_json::from_str::<serde_json::Value>(output.trim()).is_ok(),
            CheckKind::MaxChars => want
                .trim()
                .parse::<usize>()
                .is_ok_and(|n| output.chars().count() <= n),
        };
        if !ok {
            fails.push(if c.kind.takes_value() {
                format!("{} {}", c.kind.label(), want.trim())
            } else {
                c.kind.label().to_string()
            });
        }
    }
    fails
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RowResult {
    pub index: usize,
    pub pass: bool,
    #[serde(default)]
    pub fails: Vec<String>,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub usd: f64,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub secs: f32,
    /// The run of this row (its record in the run history).
    #[serde(default)]
    pub run_id: String,
}

impl RowResult {
    pub fn new(index: usize, output: &str, fails: Vec<String>) -> Self {
        Self {
            index,
            pass: fails.is_empty(),
            fails,
            output: output.chars().take(KEEP_CHARS).collect(),
            ..Self::default()
        }
    }
}

/// One run of a suite.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SuiteRun {
    pub suite: String,
    pub started: u64,
    /// Version of the canvas it ran (see `versions`).
    #[serde(default)]
    pub version: String,
    pub rows: Vec<RowResult>,
    /// Stopped before every row ran.
    #[serde(default)]
    pub stopped: bool,
}

impl SuiteRun {
    pub fn passed(&self) -> usize {
        self.rows.iter().filter(|r| r.pass).count()
    }

    pub fn usd(&self) -> f64 {
        self.rows.iter().map(|r| r.usd).sum()
    }

    pub fn tokens(&self) -> u64 {
        self.rows.iter().map(|r| r.tokens).sum()
    }

    pub fn mean_secs(&self) -> f32 {
        if self.rows.is_empty() {
            0.0
        } else {
            self.rows.iter().map(|r| r.secs).sum::<f32>() / self.rows.len() as f32
        }
    }
}

/// Rows that got better (failed before, pass now), worse, and stayed, against `before`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compare {
    pub better: Vec<usize>,
    pub worse: Vec<usize>,
    pub same: usize,
}

pub fn compare(before: &SuiteRun, now: &SuiteRun) -> Compare {
    let mut c = Compare::default();
    for r in &now.rows {
        match before.rows.iter().find(|b| b.index == r.index) {
            Some(b) if b.pass && !r.pass => c.worse.push(r.index),
            Some(b) if !b.pass && r.pass => c.better.push(r.index),
            Some(_) => c.same += 1,
            None => {}
        }
    }
    c
}

/// Folder of a suite's results (None: no save path).
pub fn dir(doc_id: &str, suite: &str) -> Option<PathBuf> {
    let store = crate::store::store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    // The document's folder as every history folder names it: "save as" copies it and
    // start-up pruning keeps the current one by that name.
    Some(
        store
            .with_file_name(format!("{stem}-evals"))
            .join(crate::versions::safe_id(doc_id)?)
            .join(safe(suite)),
    )
}

pub fn save(doc_id: &str, run: &SuiteRun) -> Result<(), String> {
    let dir = dir(doc_id, &run.suite).ok_or("저장 위치를 알 수 없습니다")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Names that differ only in signs share a folder ("기본 평가", "기본_평가"): the
    // name's hash keeps their files apart.
    let tag = &crate::skills::sha256_hex(run.suite.as_bytes())[..8];
    let path = dir.join(format!("run-{}-{tag}.json", run.started));
    let json = serde_json::to_vec_pretty(run).map_err(|e| e.to_string())?;
    // Beside it first: each row writes over the ones before it, and a full disk in the middle
    // took them along.
    crate::store::replace_file(&path, &json).map_err(|e| e.to_string())
}

/// A renamed suite keeps its results: its runs go under the new name (they are found by
/// name, and a rename lost the history and the "compared with last time").
pub fn rename(doc_id: &str, old: &str, new: &str) -> Result<(), String> {
    let Some(from) = dir(doc_id, old) else {
        return Ok(());
    };
    let Ok(entries) = std::fs::read_dir(&from) else {
        return Ok(());
    };
    for e in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else {
            continue;
        };
        let Ok(mut run) = serde_json::from_str::<SuiteRun>(&text) else {
            continue;
        };
        if run.suite != old {
            continue;
        }
        run.suite = new.to_string();
        save(doc_id, &run)?;
        let _ = std::fs::remove_file(e.path());
    }
    Ok(())
}

/// The suite's runs, newest first.
pub fn list(doc_id: &str, suite: &str) -> Vec<SuiteRun> {
    let Some(dir) = dir(doc_id, suite) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<SuiteRun> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| serde_json::from_str::<SuiteRun>(&t).ok())
        // Only this suite's: another whose name maps to the same folder was compared
        // as this one's last run.
        .filter(|r| r.suite == suite)
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.started));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A11 (2026-11-25): two suites whose names share a folder keep their own runs.
    #[test]
    fn suites_sharing_a_folder_keep_their_own_runs() {
        let doc = format!("doc-a11-{}", std::process::id());
        let (a, b) = ("기본 평가", "기본_평가");
        assert_eq!(dir(&doc, a), dir(&doc, b), "the same folder");
        for name in [a, b] {
            save(
                &doc,
                &SuiteRun {
                    suite: name.to_string(),
                    started: 1_000,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert_eq!(list(&doc, a).len(), 1);
        assert_eq!(
            list(&doc, b).len(),
            1,
            "same second: neither file overwrote the other"
        );
        assert_eq!(list(&doc, b)[0].suite, b);
        if let Some(d) = dir(&doc, a) {
            let _ = std::fs::remove_dir_all(d.parent().unwrap());
        }
    }

    #[test]
    fn csv_and_jsonl_read_into_rows() {
        let rows =
            csv_rows("question,expected\n\"Hi, there\",\"say \"\"hi\"\"\"\n\"two\nlines\",b\n")
                .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["question"], "Hi, there");
        assert_eq!(rows[0]["expected"], "say \"hi\"");
        assert_eq!(rows[1]["question"], "two\nlines");
        let j = jsonl_rows("{\"q\": \"a\", \"n\": 3}\n\n{\"q\": \"b\"}\n").unwrap();
        assert_eq!(j[0]["n"], "3");
        assert_eq!(j[1]["q"], "b");
        assert!(jsonl_rows("[1]").is_err());
        let vars = row_vars(&rows[0]);
        assert!(vars.iter().any(|v| v.name == "expected"));
    }

    /// A dataset saved by Excel or Notepad (CP949, UTF-16) reads like an attachment does,
    /// and rows past the limit are counted, not silently dropped.
    #[test]
    fn datasets_decode_like_attachments_and_report_truncation() {
        let dir = crate::store::TestDir::new("pc_evals_data");
        let cp949 = dir.path().join("ko.csv");
        let (bytes, _, _) = encoding_rs::EUC_KR.encode("질문,정답\n하늘,파랑\n");
        std::fs::write(&cp949, &bytes).unwrap();
        let got = load_rows(&cp949.display().to_string()).expect("CP949 dataset");
        assert_eq!(got.rows[0]["질문"], "하늘");
        let utf16 = dir.path().join("u16.csv");
        let mut bytes = vec![0xFF, 0xFE];
        for w in "q,a\nx,y\n".encode_utf16() {
            bytes.extend(w.to_le_bytes());
        }
        std::fs::write(&utf16, &bytes).unwrap();
        let got = load_rows(&utf16.display().to_string()).expect("UTF-16 dataset");
        assert_eq!(got.rows[0]["q"], "x");
        let big = dir.path().join("big.csv");
        let mut text = String::from("q\n");
        for i in 0..MAX_ROWS + 7 {
            text.push_str(&format!("r{i}\n"));
        }
        std::fs::write(&big, text).unwrap();
        let got = load_rows(&big.display().to_string()).unwrap();
        assert_eq!(got.rows.len(), MAX_ROWS);
        assert_eq!(got.total, MAX_ROWS + 7, "the dropped rows were not counted");
    }

    /// A failed check reads in the screen's language (the empty-value note was Korean on
    /// an English screen).
    #[test]
    fn a_failed_check_reads_in_english() {
        use crate::i18n::Lang;
        let row: Row = [("expected".to_string(), " ".to_string())].into();
        let checks = [
            Check {
                kind: CheckKind::NotContains,
                value: "{{expected}}".to_string(),
                ..Check::default()
            },
            Check {
                kind: CheckKind::Contains,
                value: "서울".to_string(),
                ..Check::default()
            },
        ];
        let fails = grade("부산", false, &row, &checks);
        assert_eq!(fails.len(), 2, "{fails:?}");
        assert_eq!(
            fail_text(Lang::En, &fails[0]),
            "Does not contain (the value to check is empty)"
        );
        assert_eq!(fail_text(Lang::En, &fails[1]), "Contains 서울");
        assert_eq!(fail_text(Lang::Ko, &fails[0]), fails[0]);
        assert_eq!(fail_text(Lang::En, "다른 글"), "다른 글");
    }

    #[test]
    fn grading_fills_columns_and_fails_a_failed_node() {
        let row: Row = [("expected".to_string(), "서울".to_string())].into();
        let c = |kind, value: &str| Check {
            kind,
            value: value.to_string(),
            ..Check::default()
        };
        let checks = vec![
            c(CheckKind::Contains, "{{expected}}"),
            c(CheckKind::NotContains, "모르겠"),
            c(CheckKind::MaxChars, "20"),
        ];
        assert!(grade("수도는 서울입니다", false, &row, &checks).is_empty());
        let f = grade("수도는 부산입니다", false, &row, &checks);
        assert_eq!(f, vec!["포함 서울".to_string()]);
        assert_eq!(
            grade("서울", true, &row, &checks).len(),
            3,
            "a failed node passes nothing"
        );
        assert!(
            grade("x", false, &row, &[]).is_empty(),
            "no checks: did not fail"
        );
        assert!(!grade("x", true, &row, &[]).is_empty());
        assert!(grade("{\"a\":1}", false, &row, &[c(CheckKind::Json, "")]).is_empty());
        assert!(!grade("{a:1}", false, &row, &[c(CheckKind::Json, "")]).is_empty());
        assert!(grade("abc123", false, &row, &[c(CheckKind::Regex, r"\d{3}$")]).is_empty());
        assert!(
            !grade("abc", false, &row, &[c(CheckKind::Regex, "(")]).is_empty(),
            "a broken pattern fails"
        );
    }

    #[test]
    fn compare_finds_better_and_worse_rows() {
        let run = |passes: &[bool]| SuiteRun {
            rows: passes
                .iter()
                .enumerate()
                .map(|(i, p)| RowResult {
                    index: i,
                    pass: *p,
                    ..RowResult::default()
                })
                .collect(),
            ..SuiteRun::default()
        };
        let c = compare(&run(&[true, false, true]), &run(&[false, true, true, true]));
        assert_eq!(c.worse, vec![0]);
        assert_eq!(c.better, vec![1]);
        assert_eq!(c.same, 1);
    }
}
