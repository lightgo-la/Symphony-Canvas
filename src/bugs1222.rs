//! The defects of docs/BUG_ANALYSIS_2026-12-22.md in plain functions: each test failed
//! before its fix.
use crate::i18n::Lang;
use std::path::Path;

fn sheets(text: &str) -> Vec<(String, bool, Vec<Vec<String>>)> {
    let d = crate::reportdesign::Design::plain();
    let b = crate::filegen::render(Lang::Ko, Path::new("a.xlsx"), text, "t", &d).unwrap();
    crate::attach::excel_sheets(&b).unwrap()
}

#[test]
fn a_name_with_a_colon_is_refused_or_kept() {
    let dir = std::env::temp_dir().join(format!("symphony-ads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let got = crate::exec::write_file(&dir, "회의록 10:30.md", "본문");
    let files: Vec<(String, u64)> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.metadata().unwrap().len(),
            )
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        got.is_err() || files.iter().any(|f| f.1 > 0),
        "said {got:?}; the folder holds {files:?}"
    );
}

#[test]
fn five_point_zero_is_a_number_in_excel() {
    let d = crate::reportdesign::Design::plain();
    let b = crate::filegen::render(
        Lang::Ko,
        Path::new("a.xlsx"),
        "| 이름 | 점수 |\n|---|---|\n| 가 | 4.5 |\n| 나 | 5.0 |\n| 다 | 3.8 |\n| 라 | 1,200.5 |",
        "t",
        &d,
    )
    .unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
    let mut x = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut x)
        .unwrap();
    let words: Vec<&str> = ["5.0", "1,200.5"]
        .into_iter()
        .filter(|v| x.contains(&format!(">{v}<")))
        .collect();
    assert!(words.is_empty(), "written as words: {words:?}");
}

#[test]
fn a_code_block_does_not_take_the_reports_place() {
    let s = sheets(
        "# 보고\n\n| 품목 | 금액 |\n|---|---|\n| 라떼 | 4500 |\n\n설명입니다.\n\n```json\n{\"a\":1}\n```\n",
    );
    assert!(
        format!("{s:?}").contains("라떼"),
        "the workbook holds {s:?}"
    );
}

#[test]
fn minus_before_the_currency_is_a_number() {
    let v: Vec<Option<f64>> = ["-₩3,000", "-$5", "₩5,000"]
        .iter()
        .map(|s| crate::dataprof::number(s))
        .collect();
    assert_eq!(v, [Some(-3000.0), Some(-5.0), Some(5000.0)]);
}

#[test]
fn two_lines_of_prose_are_no_table() {
    let t = crate::dataprof::tables_from_text(
        Lang::Ko,
        "입력",
        "회의 요약입니다.\n예산, 일정을 정했습니다.",
        true,
    );
    assert!(t.is_empty(), "{} table(s)", t.len());
}

#[test]
fn big_numbers_in_json_survive_an_edit() {
    let text = r#"[{"id":12345678901234567890123,"n":1,"b":{"z":1,"a":2}}]"#;
    let mut g = crate::editwin::tables_in(text).remove(0);
    let c = g.rows[0].iter().position(|h| h == "n").unwrap();
    g.rows[1][c] = "2".into();
    g.dirty = true;
    let out = g.put(text);
    assert!(out.contains("12345678901234567890123"), "{out}");
}

#[test]
fn paragraphs_survive_reading_a_word_file_back() {
    let d = crate::reportdesign::Design::plain();
    let dir = std::env::temp_dir().join(format!("symphony-back-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.docx");
    std::fs::write(
        &p,
        crate::filegen::render(Lang::Ko, &p, "첫 문단.\n\n둘째 문단.", "t", &d).unwrap(),
    )
    .unwrap();
    let back = crate::editwin::read_back(&p.display().to_string()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let n = crate::filegen::blocks(&back).len();
    assert_eq!(n, 2, "read back {back:?}: {n} paragraph(s)");
}

#[test]
fn every_table_goes_in_the_csv_or_it_says_so() {
    let d = crate::reportdesign::Design::plain();
    let b = crate::filegen::render(
        Lang::Ko,
        Path::new("a.csv"),
        "| a |\n|---|\n| 첫표 |\n\n글\n\n| b |\n|---|\n| 둘째표 |\n",
        "t",
        &d,
    )
    .unwrap();
    let s = String::from_utf8(b).unwrap();
    assert!(s.contains("둘째표"), "{s:?}");
}

#[test]
fn a_network_path_with_mixed_slashes() {
    let v: Vec<bool> = [
        "\\\\h\\s",
        "\\/h/s/x.png",
        "/\\h/s",
        "\\??\\UNC\\h\\s\\x.png",
    ]
    .iter()
    .map(|p| crate::media::is_network_path(p))
    .collect();
    assert_eq!(v, [true; 4]);
}

#[test]
fn an_ordinary_dash_is_not_marked_in_csv() {
    assert_eq!(crate::filegen::safe_cell("-"), "-");
}

/// L3: names Windows keeps for devices, or cannot show, are refused with the reason.
#[cfg(windows)]
#[test]
fn a_device_or_dotted_name_is_refused() {
    let dir = std::env::temp_dir().join(format!("symphony-names-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("v1.2")).unwrap();
    let write = |name: &str| crate::exec::write_file(&dir, name, "본문").is_ok();
    let bad = ["CON.txt", "sub/NUL", "a.", "b?.md", "x|y.md"].map(write);
    let good = ["console.txt", "회의록 10-30.md", "v1.2/노트.md", "./a.md"].map(write);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(bad, [false; 5]);
    assert_eq!(good, [true; 4]);
}

/// N16: a document whose last card has the largest number there is opens, its links with
/// it, and the next card gets a number of its own.
#[test]
fn a_document_with_the_largest_number_opens() {
    let card =
        |id: usize| crate::node::PromptNode::new(id, format!("{id}"), "p".into(), true, [0.0, 0.0]);
    let mut last = card(3);
    last.inputs = vec![usize::MAX];
    last.input_branch.insert(usize::MAX, "예".into());
    let doc = crate::store::StoredDoc {
        nodes: vec![card(1), card(usize::MAX), last],
        next_id: usize::MAX,
        ..Default::default()
    };
    let dir = std::env::temp_dir().join(format!("symphony-far-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("far.json");
    std::fs::write(&path, doc.to_json().unwrap()).unwrap();
    let back = crate::store::load_from(&path);
    let _ = std::fs::remove_dir_all(&dir);
    let back = back.unwrap();
    let far = back.nodes[1].id;
    assert_eq!(back.nodes[2].inputs, [far]);
    assert!(back.nodes[2].input_branch.contains_key(&far));
    assert!(back.next_id > far && back.nodes.iter().all(|n| n.id < back.next_id));
}

/// N17: sheet names Excel holds to be the same are told apart, and a cell with a line break
/// in quotes stays in its row.
#[test]
fn sheet_names_differ_and_quoted_line_breaks_stay() {
    let table = |name: &str| format!("## {name}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n");
    let s = sheets(&(table("Отчёт") + &table("ОТЧЁТ") + &table(&"😀".repeat(20))));
    let mut names: Vec<String> = s.iter().map(|s| s.0.to_lowercase()).collect();
    assert!(
        names.iter().all(|n| n.encode_utf16().count() <= 31),
        "{names:?}"
    );
    names.sort();
    names.dedup();
    assert_eq!(names.len(), s.len(), "{s:?}");
    let s = sheets("이름,메모\n가,\"첫 줄\n둘째 줄\"\n나,끝\n");
    let rows = &s[0].2;
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(
        rows[1][1].contains("첫 줄") && rows[1][1].contains("둘째 줄"),
        "{rows:?}"
    );
}

/// V8: how a word is read (furigana) is not part of the cell's words.
#[test]
fn furigana_is_not_read_as_words() {
    use std::io::Write as _;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in [
        ("[Content_Types].xml", "<Types/>"),
        (
            "xl/workbook.xml",
            r#"<workbook><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh><phoneticPr fontId="1"/></si></sst>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
        ),
    ] {
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    let book = z.finish().unwrap().into_inner();
    let s = crate::attach::excel_sheets(&book).unwrap();
    assert_eq!(s[0].2[0][0], "東京");
}

struct R(u64);
impl R {
    fn n(&mut self, m: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % m.max(1) as u64) as usize
    }
    fn of<'a>(&mut self, a: &[&'a str]) -> &'a str {
        a[self.n(a.len())]
    }
}
const BITS: &[&str] = &[
    "|",
    "||",
    "\\|",
    "\\",
    "`",
    "```",
    "```json",
    "```html\n",
    "~~~",
    "**",
    "*",
    "__",
    "_",
    "#",
    "## ",
    "###### ",
    "- ",
    "* ",
    "+ ",
    "1. ",
    "10) ",
    "> ",
    "---",
    "|---|",
    "|:-:|--:|",
    "| a | b |\n|---|---|\n| 1 | 2 |\n",
    "\n",
    "\n\n",
    "\r\n",
    "\r",
    "\t",
    " ",
    "　",
    "\u{200b}",
    "\u{feff}",
    "\u{0}",
    "\u{1}",
    "\u{b}",
    "\u{fffe}",
    "\u{202e}",
    "가",
    "라떼",
    "합계",
    "é",
    "e\u{301}",
    "👩‍👩‍👧",
    "🎉",
    "ß",
    "İ",
    "ﬀ",
    "\"",
    "'",
    "\"\"",
    ",",
    ";",
    ":",
    "：",
    "{",
    "}",
    "[",
    "]",
    "{}",
    "[]",
    "[{\"a\":1},{\"b\":[1,2]}]",
    "{\"a\":{\"b\":null}}",
    "{{input}}",
    "{{",
    "}}",
    "{{#항목}}",
    "{{/항목}}",
    "{{항목.이름}}",
    "{{이름|기본}}",
    "<br>",
    "<br/>",
    "<",
    ">",
    "</w:t>",
    "&amp;",
    "&",
    "&#0;",
    "&#x110000;",
    "&lt;",
    "<table>",
    "<script>",
    "]]>",
    "=",
    "=1+1",
    "+1",
    "-1",
    "@a",
    "1,234",
    "1,23,4",
    "-1,234.50",
    "(1,234)",
    "₩1,000",
    "$-5",
    "10%",
    "1e400",
    "1E5",
    "0012",
    "12345678901234567890",
    "0.1",
    "NaN",
    "inf",
    "-inf",
    "−5",
    "2026-12-22",
    "2026.12.22.",
    "12/31/1899",
    "9999-12-31",
    "2026-02-30",
    "24:00",
    "http://a.b/c?d=e|f",
    "[글](http://a)",
    "![x](data:)",
    "[1]",
    "SUM(",
    "A1:B2",
    "'S 3'!A1",
    "$A$1",
    "XFD1048576",
    "A1048577",
    "#REF!",
    "\"abc",
    "(",
    ")",
    ")%",
    "^",
    "[@a]",
    "표1[[#All],[x]]",
    "묶기: 지역",
    "열: 매출",
    "name: ",
    "---\nname: a\n---\n",
    "data: {\"a\":1}\n\n",
    "event: x\n",
    "[오류",
    "[저장됨: C:\\a.xlsx]",
    "저장: C:\\a\\b.docx",
    "C:\\",
    "\\\\?\\C:\\x",
    "..\\..",
    "~",
    "%",
    "$",
    "$1",
    "$ARGUMENTS",
    "${x}",
];
fn text(r: &mut R) -> String {
    let mut s = String::new();
    let n = [1, 2, 3, 5, 8, 14, 30, 60][r.n(8)];
    for _ in 0..n {
        match r.n(12) {
            0 => s.push(char::from_u32(r.n(0x11_0000) as u32).unwrap_or('?')),
            1 => s.push_str(&"가".repeat(r.n(80))),
            2 => s.push_str(&" ".repeat(r.n(9))),
            _ => s.push_str(r.of(BITS)),
        }
    }
    s
}
fn table(r: &mut R) -> String {
    let c = 1 + r.n(6);
    let mut s = String::new();
    if r.n(2) == 0 {
        s.push_str(&text(r));
        s.push('\n');
    }
    for row in 0..(1 + r.n(9)) {
        s.push('|');
        for _ in 0..(if r.n(6) == 0 { 1 + r.n(9) } else { c }) {
            let t = text(r).replace(['\n', '\r'], "");
            let t: String = t.chars().take(30).collect();
            s.push_str(&t);
            s.push('|');
        }
        s.push('\n');
        if row == 0 {
            s.push_str(&format!("{}|\n", "|---".repeat(c)));
        }
    }
    if r.n(2) == 0 {
        s.push_str(&text(r));
    }
    s
}

/// Random words, tables and marks go through what reads and writes them without a panic,
/// and a table put back unchanged reads the same.
#[test]
fn random_texts_break_nothing() {
    let d = crate::reportdesign::Design::plain();
    let mut r = R(0x9E37_79B9_7F4A_7C15);
    for i in 0..600 {
        let t = if i % 2 == 0 {
            text(&mut r)
        } else {
            table(&mut r)
        };
        let u = text(&mut r);
        for ext in ["html", "rtf", "csv", "tsv", "json", "svg", "py"] {
            let _ = crate::filegen::render(Lang::Ko, Path::new(&format!("a.{ext}")), &t, &u, &d);
        }
        if i % 20 == 0 {
            for ext in ["docx", "xlsx", "pptx", "hwpx"] {
                let name = format!("a.{ext}");
                let _ = crate::filegen::render(Lang::Ko, Path::new(&name), &t, &u, &d);
            }
        }
        for g in crate::editwin::tables_in(&t) {
            let same = g.clone().put(&t);
            let again = crate::editwin::tables_in(&same);
            assert!(
                again.iter().any(|a| a.rows == g.rows),
                "{t:?} put back as {same:?}"
            );
        }
        crate::writeon::join(&t, &u);
        crate::editwin::change_summary(Lang::Ko, &t, &u);
        for table in crate::dataprof::tables_from_text(Lang::Ko, "a.csv", &t, false) {
            crate::dataprof::report(Lang::Ko, &table, &crate::dataprof::Spec::parse(&u));
        }
        crate::formfill::places(&t);
        crate::officeread::xml_text(&t);
        crate::sheetcalc::pieces(&t);
        crate::sheetcalc::shared_from(&t, 1_048_000, 16_000);
        let _ = crate::skills::split_front_matter(&t);
        crate::knowledge::chunk_text(&t, 1 + t.len() % 50);
        crate::liveground::parse_claims(&t);
        crate::reportview::sections(&t, &u);
        let _ = crate::attach::decode(t.as_bytes());
    }
}
