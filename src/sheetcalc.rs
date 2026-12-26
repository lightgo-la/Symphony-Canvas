//! Excel formulas as text: their cell references moved when rows are put in, and their
//! results worked out. A filled form's totals are written into the file with it: a file
//! viewer, a mail preview and this app's own reader show the result kept in the file, and
//! that was the empty form's (0).
//!
//! What this does not know (a lookup, an array, a number format as text) is said so, never
//! guessed: the caller leaves the result out and Excel works it out when it opens the file.

use std::collections::HashMap;

/// A cell in a formula: `$B$3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) col: u32,
    pub(crate) row: u32,
    pub(crate) col_fixed: bool,
    pub(crate) row_fixed: bool,
}

/// What a reference names: a cell or a range of them, whole columns, whole rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Cells(At, Option<At>),
    /// `$A:B` and `$1:$2`, each edge with its `$`.
    Cols((bool, u32), (bool, u32)),
    Rows((bool, u32), (bool, u32)),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Text(String),
    Num(f64),
    /// `sheet` as named, its quotes off; `outside` one in another workbook, or a span of
    /// sheets.
    Ref {
        sheet: Option<String>,
        outside: bool,
        span: Span,
    },
    /// A function's name, a defined name, `TRUE`.
    Name(String),
    /// `Table[[#This Row],[col]]`'s bracket part.
    Bracket,
    Error(String),
    Op(&'static str),
    Space,
    Other,
}

/// A token, where it is in the formula, and where its reference starts in it (after the
/// sheet's name).
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) tok: Tok,
    pub(crate) at: std::ops::Range<usize>,
    pub(crate) bare: usize,
}

const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;

pub(crate) fn col_number(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut n = 0;
    for c in letters.bytes() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + u32::from(c.to_ascii_uppercase() - b'A') + 1;
    }
    (n <= MAX_COL).then_some(n)
}

pub(crate) fn col_name(mut col: u32) -> String {
    let mut out = Vec::new();
    while col > 0 {
        let rem = (col - 1) % 26;
        out.push((b'A' + rem as u8) as char);
        col = (col - 1) / 26;
    }
    out.iter().rev().collect()
}

/// `B12` → (column 2, row 12).
pub(crate) fn cell_ref(r: &str) -> Option<(u32, u32)> {
    let letters = r.len()
        - r.trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len();
    Some((col_number(&r[..letters])?, r[letters..].parse().ok()?))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?')
}

/// `$B$3` at the start of `s`: the cell and its length.
fn read_at(s: &str) -> Option<(At, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    let col_fixed = b.first() == Some(&b'$');
    i += usize::from(col_fixed);
    let from = i;
    while b.get(i).is_some_and(u8::is_ascii_alphabetic) {
        i += 1;
    }
    let col = col_number(&s[from..i])?;
    let row_fixed = b.get(i) == Some(&b'$');
    i += usize::from(row_fixed);
    let from = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let row: u32 = s[from..i].parse().ok()?;
    if row == 0 || row > MAX_ROW || s[from..].starts_with('0') {
        return None;
    }
    let at = At {
        col,
        row,
        col_fixed,
        row_fixed,
    };
    Some((at, i))
}

/// `$1` or `$A` at the start of `s`, of whole rows or columns.
fn read_edge(s: &str, rows: bool) -> Option<(bool, u32, usize)> {
    let fixed = s.starts_with('$');
    let from = usize::from(fixed);
    let len = s[from..]
        .bytes()
        .take_while(|c| {
            if rows {
                c.is_ascii_digit()
            } else {
                c.is_ascii_alphabetic()
            }
        })
        .count();
    let word = &s[from..from + len];
    let n = if rows {
        word.parse().ok().filter(|n| (1..=MAX_ROW).contains(n))?
    } else {
        col_number(word)?
    };
    Some((fixed, n, from + len))
}

/// A reference at the start of `s` and its length.
fn read_span(s: &str) -> Option<(Span, usize)> {
    let ends = |i: usize| {
        !s[i..]
            .chars()
            .next()
            .is_some_and(|c| is_word(c) || c == '(')
    };
    if let Some((a, i)) = read_at(s) {
        if s[i..].starts_with(':')
            && let Some((b, j)) = read_at(&s[i + 1..])
            && ends(i + 1 + j)
        {
            return Some((Span::Cells(a, Some(b)), i + 1 + j));
        }
        return ends(i).then_some((Span::Cells(a, None), i));
    }
    for rows in [false, true] {
        if let Some((fa, a, i)) = read_edge(s, rows)
            && s[i..].starts_with(':')
            && let Some((fb, b, j)) = read_edge(&s[i + 1..], rows)
            && ends(i + 1 + j)
        {
            let span = if rows {
                Span::Rows((fa, a), (fb, b))
            } else {
                Span::Cols((fa, a), (fb, b))
            };
            return Some((span, i + 1 + j));
        }
    }
    None
}

/// A sheet's name and its `!` at the start of `s`: the name, whether it is in another
/// workbook or a span of sheets, and the length.
fn read_sheet(s: &str) -> Option<(String, bool, usize)> {
    if let Some(rest) = s.strip_prefix('\'') {
        let mut name = String::new();
        let mut chars = rest.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c != '\'' {
                name.push(c);
            } else if chars.peek().is_some_and(|(_, n)| *n == '\'') {
                name.push('\'');
                chars.next();
            } else {
                let end = 1 + i + 1;
                return s[end..].starts_with('!').then(|| {
                    let outside = name.contains(['[', ':']);
                    (name, outside, end + 1)
                });
            }
        }
        return None;
    }
    let mut end = 0;
    let mut outside = false;
    if s.starts_with('[') {
        end = s.find(']')? + 1;
        outside = true;
    }
    let name_len: usize = s[end..]
        .chars()
        .take_while(|c| is_word(*c) || *c == ':')
        .map(char::len_utf8)
        .sum();
    let name = &s[end..end + name_len];
    if name.is_empty() || !s[end + name_len..].starts_with('!') {
        return None;
    }
    Some((
        name.to_string(),
        outside || name.contains(':'),
        end + name_len + 1,
    ))
}

const OPS: [&str; 20] = [
    "<=", ">=", "<>", "+", "-", "*", "/", "^", "&", "=", "<", ">", "%", "(", ")", ",", ":", "{",
    "}", ";",
];

/// A formula's pieces, in order, covering all of it.
pub(crate) fn pieces(f: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut i = 0;
    while i < f.len() {
        let s = &f[i..];
        let c = s.chars().next().expect("a character is left");
        let mut bare = i;
        let (tok, len) = if c == '"' {
            let mut words = String::new();
            let mut end = s.len();
            let mut chars = s.char_indices().skip(1).peekable();
            while let Some((j, ch)) = chars.next() {
                if ch != '"' {
                    words.push(ch);
                } else if chars.peek().is_some_and(|(_, n)| *n == '"') {
                    words.push('"');
                    chars.next();
                } else {
                    end = j + 1;
                    break;
                }
            }
            (Tok::Text(words), end)
        } else if c.is_whitespace() {
            (Tok::Space, c.len_utf8())
        } else if let Some((sheet, outside, n)) = read_sheet(s) {
            bare = i + n;
            match read_span(&s[n..]) {
                Some((span, len)) => (
                    Tok::Ref {
                        sheet: Some(sheet),
                        outside,
                        span,
                    },
                    n + len,
                ),
                // `Sheet1!name`, `Sheet1!#REF!`: nothing here moves it.
                None => (Tok::Other, n),
            }
        } else if let Some((span, len)) = read_span(s) {
            let tok = Tok::Ref {
                sheet: None,
                outside: false,
                span,
            };
            (tok, len)
        } else if c.is_ascii_digit()
            || (c == '.' && s[1..].starts_with(|d: char| d.is_ascii_digit()))
        {
            let digits = |from: usize| s[from..].bytes().take_while(u8::is_ascii_digit).count();
            let mut end = digits(0);
            if s[end..].starts_with('.') {
                end += 1 + digits(end + 1);
            }
            if s[end..].starts_with(['e', 'E']) {
                let sign = usize::from(s[end + 1..].starts_with(['+', '-']));
                let n = digits(end + 1 + sign);
                if n > 0 {
                    end += 1 + sign + n;
                }
            }
            match s[..end].parse() {
                Ok(n) => (Tok::Num(n), end),
                Err(_) => (Tok::Other, end),
            }
        } else if c == '#' {
            let len: usize = s
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || "#/!?".contains(*ch))
                .map(char::len_utf8)
                .sum();
            (Tok::Error(s[..len].to_ascii_uppercase()), len)
        } else if c == '[' {
            let mut depth = 0usize;
            let mut end = s.len();
            for (j, ch) in s.char_indices() {
                match ch {
                    '[' => depth += 1,
                    ']' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                if depth == 0 {
                    end = j + 1;
                    break;
                }
            }
            (Tok::Bracket, end)
        } else if is_word(c) {
            let len: usize = s
                .chars()
                .take_while(|ch| is_word(*ch))
                .map(char::len_utf8)
                .sum();
            (Tok::Name(s[..len].to_string()), len)
        } else if let Some(op) = OPS.iter().find(|op| s.starts_with(**op)) {
            (Tok::Op(op), op.len())
        } else {
            (Tok::Other, c.len_utf8())
        };
        out.push(Piece {
            tok,
            at: i..i + len,
            bare,
        });
        i += len;
    }
    out
}

fn at_text(a: At) -> String {
    format!(
        "{}{}{}{}",
        if a.col_fixed { "$" } else { "" },
        col_name(a.col),
        if a.row_fixed { "$" } else { "" },
        a.row
    )
}

/// `formula` with the references `moved` gives another place for; `None` in `moved` leaves
/// one as written, `Err` makes it `#REF!`.
fn with_refs(
    formula: &str,
    mut moved: impl FnMut(usize, &[Piece]) -> Option<Result<Span, ()>>,
) -> String {
    let parts = pieces(formula);
    let fixed = |f: bool| if f { "$" } else { "" };
    let mut out = String::with_capacity(formula.len());
    let mut from = 0;
    for (i, p) in parts.iter().enumerate() {
        if !matches!(p.tok, Tok::Ref { .. }) {
            continue;
        }
        let Some(new) = moved(i, &parts) else {
            continue;
        };
        out.push_str(&formula[from..p.bare]);
        out.push_str(&match new {
            Ok(Span::Cells(a, None)) => at_text(a),
            Ok(Span::Cells(a, Some(b))) => format!("{}:{}", at_text(a), at_text(b)),
            Ok(Span::Rows((fa, a), (fb, b))) => format!("{}{a}:{}{b}", fixed(fa), fixed(fb)),
            Ok(Span::Cols((fa, a), (fb, b))) => {
                format!("{}{}:{}{}", fixed(fa), col_name(a), fixed(fb), col_name(b))
            }
            Err(()) => "#REF!".to_string(),
        });
        from = p.at.end;
    }
    out.push_str(&formula[from..]);
    out
}

/// References to row `from` in a formula moved to row `to`; `$5`, other rows and words in
/// quotes are left as written. The row above goes along where its column is one the items
/// fill (`chained`): a running balance `=F2+D3-E3` is `=F3+D4-E4` on the next row, and
/// every item's counted from the first one's (12-22, F3).
pub(crate) fn moved_refs(
    formula: &str,
    from: u32,
    to: u32,
    chained: impl Fn(u32) -> bool,
) -> String {
    let row = |a: At, here: bool| At {
        row: if a.row_fixed {
            a.row
        } else if a.row == from {
            to
        } else if here && a.row + 1 == from && chained(a.col) {
            to - 1
        } else {
            a.row
        },
        ..a
    };
    with_refs(formula, |i, parts| match &parts[i].tok {
        Tok::Ref {
            span: Span::Cells(a, b),
            outside: false,
            sheet,
        } => {
            let here = sheet.is_none();
            Some(Ok(Span::Cells(row(*a, here), b.map(|b| row(b, here)))))
        }
        _ => None,
    })
}

/// A formula shared from a cell, as the cell `rows` down and `cols` right of it has it.
pub(crate) fn shared_from(formula: &str, rows: i64, cols: i64) -> String {
    let step = |n: u32, by: i64, fixed: bool, most: u32| {
        let n = if fixed {
            i64::from(n)
        } else {
            i64::from(n) + by
        };
        u32::try_from(n)
            .ok()
            .filter(|n| (1..=most).contains(n))
            .ok_or(())
    };
    let shift = |a: At| -> Result<At, ()> {
        Ok(At {
            row: step(a.row, rows, a.row_fixed, MAX_ROW)?,
            col: step(a.col, cols, a.col_fixed, MAX_COL)?,
            ..a
        })
    };
    with_refs(formula, |i, parts| match &parts[i].tok {
        Tok::Ref {
            span: Span::Cells(a, b),
            ..
        } => Some(shift(*a).and_then(|a| {
            let b = b.map(shift).transpose()?;
            Ok(Span::Cells(a, b))
        })),
        // Whole columns too: `D:D` stayed `C:C` a column to the right (12-22, F4).
        Tok::Ref {
            span: Span::Cols((fa, a), (fb, b)),
            ..
        } => Some(step(*a, cols, *fa, MAX_COL).and_then(|a| {
            let b = step(*b, cols, *fb, MAX_COL)?;
            Ok(Span::Cols((*fa, a), (*fb, b)))
        })),
        Tok::Ref {
            span: Span::Rows((fa, a), (fb, b)),
            ..
        } => Some(step(*a, rows, *fa, MAX_ROW).and_then(|a| {
            let b = step(*b, rows, *fb, MAX_ROW)?;
            Ok(Span::Rows((*fa, a), (*fb, b)))
        })),
        _ => None,
    })
}

/// Rows put into a sheet: `count` of them before row `at`, to hold the items made from row
/// `row` down to row `last` (numbered as they are afterwards).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    pub(crate) at: u32,
    pub(crate) count: u32,
    pub(crate) row: u32,
    pub(crate) last: u32,
}

impl Rows {
    pub(crate) fn moved(&self, row: u32) -> u32 {
        if row >= self.at {
            row + self.count
        } else {
            row
        }
    }

    /// A range's first and last row: one over the items' row goes on to the last item (a
    /// total of one item, or of fewer rows than there are items, added up only those).
    pub(crate) fn span(&self, a: u32, b: u32) -> (u32, u32) {
        let end = self.moved(b);
        let end = if a <= self.row && b >= self.row {
            end.max(self.last)
        } else {
            end
        };
        (self.moved(a), end)
    }

    /// Where the form's own `row` is for a list of formulas over the rows the form has for
    /// its items: those are places (the first item, the second), which the rows put in
    /// between them do not move.
    fn placed(&self, row: u32) -> u32 {
        if row <= self.last - self.count.min(self.last) {
            row
        } else {
            self.moved(row)
        }
    }
}

/// Which ranges over the items' row go on to the last item: all of them, or (in a formula
/// of the items themselves, whose `B3:C3` is that item's own) those with fixed rows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    All,
    Fixed,
    /// A formula of a list that goes over the items one by one (`=견적!A3`, `=견적!A4` …):
    /// each names one item's row.
    Listed,
}

/// Functions that add up or count what they are given: over one cell of the items' row
/// they mean all the items (`=SUM(D3)`, as AutoSum writes over one row).
const TOTALS: [&str; 8] = [
    "SUM", "AVERAGE", "COUNT", "COUNTA", "MAX", "MIN", "SUBTOTAL", "PRODUCT",
];

/// A formula after rows were put into `sheet`. `own`: the formula is on that sheet, so a
/// reference with no sheet's name is to it.
pub(crate) fn grown(formula: &str, own: bool, sheet: &str, rows: &Rows, reach: Reach) -> String {
    with_refs(formula, |i, parts| {
        let Tok::Ref {
            sheet: named,
            outside: false,
            span,
        } = &parts[i].tok
        else {
            return None;
        };
        let here = match named {
            Some(n) => n.to_lowercase() == sheet.to_lowercase(),
            None => own,
        };
        if !here {
            return None;
        }
        let fits = |r: u32| r <= MAX_ROW;
        if reach == Reach::Listed {
            let at = |a: At| At {
                row: rows.placed(a.row).min(MAX_ROW),
                ..a
            };
            return match *span {
                Span::Cells(a, b) => Some(Ok(Span::Cells(at(a), b.map(at)))),
                _ => None,
            };
        }
        // A range down to the sheet's last row stays one: it became `#REF!` (12-22, F8).
        match *span {
            Span::Cols(..) => None,
            Span::Rows((fa, a), (fb, b)) => {
                let (a, b) = (rows.moved(a), rows.moved(b).min(MAX_ROW));
                Some(if fits(a) {
                    Ok(Span::Rows((fa, a), (fb, b)))
                } else {
                    Err(())
                })
            }
            Span::Cells(a, Some(b)) => {
                let spread = reach == Reach::All || (a.row_fixed && b.row_fixed);
                let (lo, hi) = if a.row <= b.row { (a, b) } else { (b, a) };
                let (r0, r1) = if spread {
                    rows.span(lo.row, hi.row)
                } else {
                    (rows.moved(lo.row), rows.moved(hi.row))
                };
                Some(if fits(r0) {
                    Ok(Span::Cells(
                        At { row: r0, ..lo },
                        Some(At {
                            row: r1.min(MAX_ROW),
                            ..hi
                        }),
                    ))
                } else {
                    Err(())
                })
            }
            Span::Cells(a, None) => {
                if reach == Reach::All
                    && a.row == rows.row
                    && rows.last > a.row
                    && totalled(i, parts)
                {
                    return Some(Ok(Span::Cells(
                        a,
                        Some(At {
                            row: rows.last,
                            ..a
                        }),
                    )));
                }
                let row = rows.moved(a.row);
                Some(if fits(row) {
                    Ok(Span::Cells(At { row, ..a }, None))
                } else {
                    Err(())
                })
            }
        }
    })
}

/// Whether the reference at `i` is by itself an argument of a function that totals.
fn totalled(i: usize, parts: &[Piece]) -> bool {
    let solid = |p: &&Piece| p.tok != Tok::Space;
    let after = parts[i + 1..].iter().find(solid);
    if !after.is_some_and(|p| matches!(p.tok, Tok::Op(")" | ","))) {
        return false;
    }
    let mut depth = 0;
    let mut before = parts[..i].iter().rev().filter(solid).peekable();
    if !before
        .peek()
        .is_some_and(|p| matches!(p.tok, Tok::Op("(" | ",")))
    {
        return false;
    }
    while let Some(p) = before.next() {
        match p.tok {
            Tok::Op(")") => depth += 1,
            Tok::Op("(") if depth > 0 => depth -= 1,
            Tok::Op("(") => {
                return before.next().is_some_and(|p| match &p.tok {
                    Tok::Name(n) => TOTALS.contains(&n.to_ascii_uppercase().as_str()),
                    _ => false,
                });
            }
            _ => {}
        }
    }
    false
}

// ── Working a formula out ───────────────────────────────────────

/// A cell's value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Blank,
    Num(f64),
    Text(String),
    Bool(bool),
    Error(String),
}

/// What this does not work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unknown;

/// Cells on a sheet: rows and columns, first to last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) sheet: usize,
    pub(crate) rows: (u32, u32),
    pub(crate) cols: (u32, u32),
}

fn area(sheet: usize, span: Span) -> Area {
    let (rows, cols) = match span {
        Span::Cells(a, b) => {
            let b = b.unwrap_or(a);
            (
                (a.row.min(b.row), a.row.max(b.row)),
                (a.col.min(b.col), a.col.max(b.col)),
            )
        }
        Span::Cols((_, a), (_, b)) => ((1, MAX_ROW), (a.min(b), a.max(b))),
        Span::Rows((_, a), (_, b)) => ((a.min(b), a.max(b)), (1, MAX_COL)),
    };
    Area { sheet, rows, cols }
}

/// The workbook a formula is worked out in.
pub(crate) trait Book {
    fn sheet(&self, name: &str) -> Option<usize>;
    /// A defined name's formula.
    fn name(&self, name: &str) -> Option<String>;
    /// The cells there are in an area, in order: (row, column). `None` when they are more
    /// than is worth reading.
    fn cells(&mut self, area: Area) -> Option<Vec<(u32, u32)>>;
    fn value(&mut self, sheet: usize, row: u32, col: u32) -> Result<Val, Unknown>;
    /// Whether a cell holds a `SUBTOTAL`, which another one leaves out.
    fn subtotal(&self, sheet: usize, row: u32, col: u32) -> bool;
    /// Rows hidden by hand or by a filter are there.
    fn hides_rows(&self, sheet: usize) -> bool;
    /// Today, in the workbook's day numbers.
    fn today(&self) -> f64;
}

#[derive(Clone, Debug)]
enum Ex {
    Val(Val),
    Area(Area),
    Neg(Box<Ex>),
    Percent(Box<Ex>),
    Two(&'static str, Box<Ex>, Box<Ex>),
    Call(String, Vec<Option<Ex>>),
}

/// How deep parentheses, functions and defined names may go.
const MAX_DEPTH: usize = 40;
/// Operators in one formula.
const MAX_OPS: usize = 400;

struct Reader<'a, B: Book> {
    parts: Vec<Piece>,
    at: usize,
    sheet: usize,
    book: &'a mut B,
    depth: usize,
    size: usize,
}

impl<B: Book> Reader<'_, B> {
    fn peek(&self) -> Option<&Tok> {
        self.parts.get(self.at).map(|p| &p.tok)
    }

    fn op(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(o)) if ops.contains(o) => {
                let o = *o;
                self.at += 1;
                Some(o)
            }
            _ => None,
        }
    }

    /// `level` 0: comparisons, then `&`, `+ -`, `* /`, `^`.
    fn level(&mut self, level: usize) -> Result<Ex, Unknown> {
        const LEVELS: [&[&str]; 5] = [
            &["<=", ">=", "<>", "=", "<", ">"],
            &["&"],
            &["+", "-"],
            &["*", "/"],
            &["^"],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.signed();
        };
        let mut left = self.level(level + 1)?;
        while let Some(op) = self.op(ops) {
            self.grown()?;
            let right = self.level(level + 1)?;
            left = Ex::Two(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    /// Excel's minus goes before its power: `-2^2` is 4.
    fn signed(&mut self) -> Result<Ex, Unknown> {
        let mut minus = 0;
        while let Some(op) = self.op(&["-", "+"]) {
            minus += usize::from(op == "-");
        }
        let mut e = self.one()?;
        while self.op(&["%"]).is_some() {
            self.grown()?;
            e = Ex::Percent(Box::new(e));
        }
        // Two are not none: `--TRUE` is 1, and `--"x"` an error.
        let times = match minus {
            0 => 0,
            n if n % 2 == 1 => 1,
            _ => 2,
        };
        for _ in 0..times {
            e = Ex::Neg(Box::new(e));
        }
        Ok(e)
    }

    /// One more operator: a formula of thousands is left to Excel.
    fn grown(&mut self) -> Result<(), Unknown> {
        self.size += 1;
        if self.size > MAX_OPS {
            Err(Unknown)
        } else {
            Ok(())
        }
    }

    fn one(&mut self) -> Result<Ex, Unknown> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Unknown);
        }
        let tok = self.peek().cloned().ok_or(Unknown)?;
        self.at += 1;
        let e = match tok {
            Tok::Num(n) => Ex::Val(Val::Num(n)),
            Tok::Text(t) => Ex::Val(Val::Text(t)),
            Tok::Error(e) => Ex::Val(Val::Error(e)),
            Tok::Ref {
                outside: false,
                sheet,
                span,
            } => {
                let sheet = match sheet {
                    Some(n) => self.book.sheet(&n).ok_or(Unknown)?,
                    None => self.sheet,
                };
                Ex::Area(area(sheet, span))
            }
            Tok::Op("(") => {
                let e = self.level(0)?;
                self.op(&[")"]).ok_or(Unknown)?;
                e
            }
            Tok::Name(n) => {
                let name = n.to_ascii_uppercase();
                if self.op(&["("]).is_some() {
                    let mut args = Vec::new();
                    if self.op(&[")"]).is_none() {
                        loop {
                            let empty = matches!(self.peek(), Some(Tok::Op("," | ")")));
                            args.push(if empty { None } else { Some(self.level(0)?) });
                            if self.op(&[","]).is_none() {
                                break;
                            }
                        }
                        self.op(&[")"]).ok_or(Unknown)?;
                    }
                    Ex::Call(name, args)
                } else if name == "TRUE" || name == "FALSE" {
                    Ex::Val(Val::Bool(name == "TRUE"))
                } else {
                    // Counted with the formula it stands in: each of twenty names made of the
                    // next one twice was a million of the last.
                    self.grown()?;
                    let f = self.book.name(&n).ok_or(Unknown)?;
                    let e = read_on(&f, self.sheet, self.book, self.depth + 1, &mut self.size)?;
                    self.depth -= 1;
                    return Ok(e);
                }
            }
            _ => return Err(Unknown),
        };
        self.depth -= 1;
        Ok(e)
    }
}

fn read<B: Book>(formula: &str, sheet: usize, book: &mut B, depth: usize) -> Result<Ex, Unknown> {
    read_on(formula, sheet, book, depth, &mut 0)
}

/// `read`, for a part of a formula that has `size` operators so far.
fn read_on<B: Book>(
    formula: &str,
    sheet: usize,
    book: &mut B,
    depth: usize,
    size: &mut usize,
) -> Result<Ex, Unknown> {
    let mut r = Reader {
        parts: pieces(formula)
            .into_iter()
            .filter(|p| p.tok != Tok::Space)
            .collect(),
        at: 0,
        sheet,
        book,
        depth,
        size: *size,
    };
    let e = r.level(0)?;
    *size = r.size;
    if r.at == r.parts.len() {
        Ok(e)
    } else {
        Err(Unknown)
    }
}

/// A number as Excel turns it to words: 15 digits, no trailing zeros.
fn number_words(n: f64) -> Result<String, Unknown> {
    if n == 0.0 {
        return Ok("0".to_string());
    }
    let size = n.abs().log10().floor() as i32;
    if !(-9..15).contains(&size) {
        return Err(Unknown);
    }
    let text = format!("{:.*}", (14 - size).max(0) as usize, n);
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    };
    // A small one with many digits it writes as `8.10000066420006E-05`.
    if size < -4 && text.len() > 12 {
        return Err(Unknown);
    }
    Ok(text)
}

/// A number with what the 16th digit on holds taken off (`2.675*100` is 267.49999999999994).
fn settled(n: f64) -> f64 {
    format!("{n:.14e}").parse().unwrap_or(n)
}

fn error(code: &str) -> Val {
    Val::Error(code.to_string())
}

/// A value as a number, or the error it gives.
fn number(v: &Val) -> Result<Result<f64, Val>, Unknown> {
    Ok(match v {
        Val::Blank => Ok(0.0),
        Val::Num(n) => Ok(*n),
        Val::Bool(b) => Ok(f64::from(u8::from(*b))),
        Val::Error(_) => Err(v.clone()),
        Val::Text(t) => match t.trim().parse::<f64>() {
            Ok(n) if n.is_finite() && !t.contains(['n', 'N', 'i', 'I']) => Ok(n),
            // Excel reads dates, amounts and percents out of words, as the PC's language
            // writes them.
            _ if t.contains(|c: char| c.is_ascii_digit()) => return Err(Unknown),
            _ => Err(error("#VALUE!")),
        },
    })
}

fn finite(n: f64) -> Val {
    if n.is_finite() {
        // Excel has no minus zero.
        Val::Num(if n == 0.0 { 0.0 } else { n })
    } else {
        error("#NUM!")
    }
}

/// Whether `a` comes before, with or after `b`: numbers, then words (large and small
/// letters alike), then TRUE and FALSE.
fn compared(a: &Val, b: &Val) -> std::cmp::Ordering {
    let blank_like = |other: &Val| match other {
        Val::Text(_) => Val::Text(String::new()),
        Val::Bool(_) => Val::Bool(false),
        _ => Val::Num(0.0),
    };
    let (a, b) = match (a, b) {
        (Val::Blank, _) => (blank_like(b), b.clone()),
        (_, Val::Blank) => (a.clone(), blank_like(a)),
        _ => (a.clone(), b.clone()),
    };
    let b = if b == Val::Blank { Val::Num(0.0) } else { b };
    let rank = |v: &Val| match v {
        Val::Text(_) => 1,
        Val::Bool(_) => 2,
        _ => 0,
    };
    match (&a, &b) {
        (Val::Num(x), Val::Num(y)) => settled(*x).total_cmp(&settled(*y)),
        (Val::Text(x), Val::Text(y)) => {
            let (x, y) = (x.to_lowercase(), y.to_lowercase());
            // Excel's order passes over hyphens: `ab` comes before `a-c`.
            let bare = |s: &str| s.replace(['-', '\''], "");
            bare(&x).cmp(&bare(&y)).then_with(|| x.cmp(&y))
        }
        (Val::Bool(x), Val::Bool(y)) => x.cmp(y),
        _ => rank(&a).cmp(&rank(&b)),
    }
}

/// Whether `compared` puts two values in Excel's order: of words, those of digits, Latin
/// and Hangul letters. Marks and other scripts have an order of their own in each country.
fn in_known_order(a: &Val, b: &Val) -> bool {
    let plain = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '가'..='힣'))
    };
    match (a, b) {
        (Val::Text(a), Val::Text(b)) => a == b || (plain(a) && plain(b)),
        _ => true,
    }
}

/// The number a cell's words are to a condition (`COUNTIF(A:A,5)` counts the words "5").
fn number_in_words(t: &str) -> Result<Option<f64>, Unknown> {
    let t = t.trim();
    match t.parse::<f64>() {
        Ok(n) if n.is_finite() && !t.contains(['n', 'N', 'i', 'I']) => Ok(Some(n)),
        // A date, an amount or a percent, read as the PC's language writes them.
        _ if t.contains(|c: char| c.is_ascii_digit())
            && t.chars()
                .all(|c| c.is_ascii_digit() || " .,:/-+%₩$()".contains(c))
            && !is_a_code(t) =>
        {
            Err(Unknown)
        }
        _ => Ok(None),
    }
}

/// `010-1234-5678`, `123-45-67890`: digits and hyphens no date is written with.
fn is_a_code(t: &str) -> bool {
    let parts: Vec<&str> = t.split('-').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && (parts.len() > 3
            || parts.iter().any(|p| p.len() > 4)
            || (parts.len() == 3 && parts[1].len() > 2))
}

/// One of SUM, COUNT and the like over numbers.
fn total(name: &str, all: &[f64]) -> Option<Val> {
    let sum = || all.iter().sum::<f64>();
    Some(match name {
        "SUM" => finite(sum()),
        "PRODUCT" if all.is_empty() => Val::Num(0.0),
        "PRODUCT" => finite(all.iter().product()),
        "COUNT" => Val::Num(all.len() as f64),
        "AVERAGE" if all.is_empty() => error("#DIV/0!"),
        "AVERAGE" => finite(sum() / all.len() as f64),
        "MAX" => finite(all.iter().copied().reduce(f64::max).unwrap_or(0.0)),
        "MIN" => finite(all.iter().copied().reduce(f64::min).unwrap_or(0.0)),
        _ => return None,
    })
}

fn rounded(name: &str, n: f64, places: f64) -> Result<Val, Unknown> {
    let places = places.trunc();
    if places.abs() > 15.0 {
        return Err(Unknown);
    }
    let by = 10f64.powi(places.abs() as i32);
    let scaled = settled(if places >= 0.0 { n * by } else { n / by });
    let whole = match name {
        "ROUNDUP" => scaled.abs().ceil().copysign(scaled),
        "ROUNDDOWN" | "TRUNC" => scaled.trunc(),
        _ => scaled.round(),
    };
    Ok(finite(if places >= 0.0 {
        whole / by
    } else {
        whole * by
    }))
}

struct Calc<'a, B: Book> {
    book: &'a mut B,
}

impl<B: Book> Calc<'_, B> {
    fn one(&mut self, e: &Ex) -> Result<Val, Unknown> {
        Ok(match e {
            Ex::Val(v) => v.clone(),
            Ex::Area(a) => {
                // A range where one value is wanted is an array to Excel.
                if a.rows.0 != a.rows.1 || a.cols.0 != a.cols.1 {
                    return Err(Unknown);
                }
                self.book.value(a.sheet, a.rows.0, a.cols.0)?
            }
            Ex::Neg(e) => match number(&self.one(e)?)? {
                Ok(n) => finite(-n),
                Err(e) => e,
            },
            Ex::Percent(e) => match number(&self.one(e)?)? {
                Ok(n) => finite(n / 100.0),
                Err(e) => e,
            },
            Ex::Two(op, a, b) => {
                // `=D3+D4+…` nests to the left as deep as it is long: from its first on.
                let mut rest = vec![(*op, b)];
                let mut first = a;
                while let Ex::Two(op, a, b) = &**first {
                    rest.push((*op, b));
                    first = a;
                }
                let mut left = self.one(first)?;
                for (op, b) in rest.into_iter().rev() {
                    let right = self.one(b)?;
                    left = self.two(op, left, right)?;
                }
                left
            }
            Ex::Call(name, args) => self.call(name, args)?,
        })
    }

    fn two(&self, op: &str, a: Val, b: Val) -> Result<Val, Unknown> {
        // The left one's error comes first, words that are no number an error too.
        if matches!(op, "+" | "-" | "*" | "/" | "^")
            && let Err(e) = number(&a)?
        {
            return Ok(e);
        }
        if let Some(e) = [&a, &b].into_iter().find(|v| matches!(v, Val::Error(_))) {
            return Ok(e.clone());
        }
        if matches!(op, "<" | ">" | "<=" | ">=") && !in_known_order(&a, &b) {
            return Err(Unknown);
        }
        let o = compared(&a, &b);
        let yes = match op {
            "=" => o.is_eq(),
            "<>" => o.is_ne(),
            "<" => o.is_lt(),
            ">" => o.is_gt(),
            "<=" => o.is_le(),
            ">=" => o.is_ge(),
            "&" => {
                return Ok(Val::Text(format!("{}{}", self.words(&a)?, self.words(&b)?)));
            }
            _ => {
                let (a, b) = match (number(&a)?, number(&b)?) {
                    (Ok(a), Ok(b)) => (a, b),
                    (Err(e), _) | (_, Err(e)) => return Ok(e),
                };
                return Ok(match op {
                    "+" => finite(a + b),
                    "-" => finite(a - b),
                    "*" => finite(a * b),
                    "/" if b == 0.0 => error("#DIV/0!"),
                    "/" => finite(a / b),
                    _ if a == 0.0 && b == 0.0 => error("#NUM!"),
                    _ if a == 0.0 && b < 0.0 => error("#DIV/0!"),
                    // Excel takes some odd roots of these (`(-8)^(1/3)` is -2).
                    _ if a < 0.0 && b.fract() != 0.0 => return Err(Unknown),
                    _ => finite(a.powf(b)),
                });
            }
        };
        Ok(Val::Bool(yes))
    }

    fn words(&self, v: &Val) -> Result<String, Unknown> {
        Ok(match v {
            Val::Blank => String::new(),
            Val::Num(n) => number_words(*n)?,
            Val::Text(t) => t.clone(),
            Val::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            Val::Error(_) => return Err(Unknown),
        })
    }

    fn is_true(&mut self, e: &Ex) -> Result<Result<bool, Val>, Unknown> {
        let v = self.one(e)?;
        if let Val::Text(t) = &v {
            return Ok(match t.to_ascii_uppercase().as_str() {
                "TRUE" => Ok(true),
                "FALSE" => Ok(false),
                _ => Err(error("#VALUE!")),
            });
        }
        Ok(number(&v)?.map(|n| n != 0.0))
    }

    /// The values in an area, its empty cells left out.
    fn all(&mut self, a: Area) -> Result<Vec<Placed>, Unknown> {
        let cells = self.book.cells(a).ok_or(Unknown)?;
        let mut out = Vec::with_capacity(cells.len());
        for (r, c) in cells {
            out.push(((r, c), self.book.value(a.sheet, r, c)?));
        }
        Ok(out)
    }

    /// What a function's arguments hold as numbers: words and TRUE in cells are left out,
    /// written in the formula they count.
    fn numbers(&mut self, args: &[Option<Ex>]) -> Result<Result<Vec<f64>, Val>, Unknown> {
        let mut out = Vec::new();
        for arg in args {
            match arg {
                Some(Ex::Area(a)) => {
                    for (_, v) in self.all(*a)? {
                        match v {
                            Val::Num(n) => out.push(n),
                            Val::Error(_) => return Ok(Err(v)),
                            _ => {}
                        }
                    }
                }
                Some(e) => {
                    let v = self.one(e)?;
                    // `MAX(IF(…,A1),5)` passes over words and blanks in A1 as `MAX(A1,5)`
                    // does, and not those written in the formula: which it was is lost here.
                    let picked = matches!(e, Ex::Call(f, _) if f.starts_with("IF"));
                    if picked && !matches!(v, Val::Num(_) | Val::Error(_)) {
                        return Err(Unknown);
                    }
                    match number(&v)? {
                        Ok(n) => out.push(n),
                        Err(e) => return Ok(Err(e)),
                    }
                }
                None => out.push(0.0),
            }
        }
        Ok(Ok(out))
    }

    fn arg<'e>(&self, args: &'e [Option<Ex>], i: usize) -> Result<&'e Ex, Unknown> {
        args.get(i).and_then(Option::as_ref).ok_or(Unknown)
    }

    fn figure(&mut self, args: &[Option<Ex>], i: usize) -> Result<Result<f64, Val>, Unknown> {
        match args.get(i) {
            None | Some(None) => Ok(Ok(0.0)),
            Some(Some(e)) => number(&self.one(e)?),
        }
    }

    fn call(&mut self, name: &str, args: &[Option<Ex>]) -> Result<Val, Unknown> {
        /// The number, or the call's result is the error it is.
        macro_rules! got {
            ($e:expr) => {
                match $e? {
                    Ok(v) => v,
                    Err(e) => return Ok(e),
                }
            };
        }
        Ok(match name {
            "SUM" | "PRODUCT" | "COUNT" | "AVERAGE" | "MAX" | "MIN" if !args.is_empty() => {
                if name == "COUNT" && args.iter().any(|a| !matches!(a, Some(Ex::Area(_)))) {
                    return Err(Unknown);
                }
                if name == "COUNT" {
                    // A cell with an error is no number, and no error of the count's.
                    let mut n = 0;
                    for a in args {
                        if let Some(Ex::Area(a)) = a {
                            let all = self.all(*a)?;
                            n += all.iter().filter(|(_, v)| matches!(v, Val::Num(_))).count();
                        }
                    }
                    return Ok(Val::Num(n as f64));
                }
                let all = got!(self.numbers(args));
                total(name, &all).ok_or(Unknown)?
            }
            "COUNTA" | "COUNTBLANK" => {
                let mut n = 0.0;
                for a in args {
                    let Some(Ex::Area(a)) = a else {
                        return Err(Unknown);
                    };
                    let all = self.all(*a)?;
                    if name == "COUNTA" {
                        n += all.iter().filter(|(_, v)| *v != Val::Blank).count() as f64;
                    } else {
                        let size =
                            f64::from(a.rows.1 - a.rows.0 + 1) * f64::from(a.cols.1 - a.cols.0 + 1);
                        let empty = |v: &Val| *v == Val::Blank || *v == Val::Text(String::new());
                        n += size - all.iter().filter(|(_, v)| !empty(v)).count() as f64;
                    }
                }
                Val::Num(n)
            }
            "SUBTOTAL" => {
                let kind = got!(self.figure(args, 0)) as u32;
                let name = match kind % 100 {
                    1 => "AVERAGE",
                    2 => "COUNT",
                    4 => "MAX",
                    5 => "MIN",
                    6 => "PRODUCT",
                    9 => "SUM",
                    _ => return Err(Unknown),
                };
                let mut all = Vec::new();
                for a in &args[1..] {
                    let Some(Ex::Area(a)) = a else {
                        return Err(Unknown);
                    };
                    if self.book.hides_rows(a.sheet) {
                        return Err(Unknown);
                    }
                    for ((r, c), v) in self.all(*a)? {
                        match v {
                            _ if self.book.subtotal(a.sheet, r, c) => {}
                            Val::Num(n) => all.push(n),
                            Val::Error(_) if name != "COUNT" => return Ok(v),
                            _ => {}
                        }
                    }
                }
                total(name, &all).ok_or(Unknown)?
            }
            "SUMPRODUCT" => {
                let mut areas = Vec::new();
                for a in args {
                    let Some(Ex::Area(a)) = a else {
                        return Err(Unknown);
                    };
                    areas.push(*a);
                }
                let first = *areas.first().ok_or(Unknown)?;
                let size = |a: &Area| (a.rows.1 - a.rows.0, a.cols.1 - a.cols.0);
                if areas.iter().any(|a| size(a) != size(&first)) {
                    return Ok(error("#VALUE!"));
                }
                // Areas of one cell it takes as values, where words and blanks are an error.
                if size(&first) == (0, 0) {
                    for a in &areas {
                        let v = self.book.value(a.sheet, a.rows.0, a.cols.0)?;
                        if !matches!(v, Val::Num(_) | Val::Error(_)) {
                            return Err(Unknown);
                        }
                    }
                }
                let mut sum = 0.0;
                for ((r, c), v) in self.all(first)? {
                    let mut product = match v {
                        Val::Num(n) => n,
                        Val::Error(_) => return Ok(v),
                        _ => 0.0,
                    };
                    for a in &areas[1..] {
                        let at = (a.rows.0 + (r - first.rows.0), a.cols.0 + (c - first.cols.0));
                        product *= match self.book.value(a.sheet, at.0, at.1)? {
                            Val::Num(n) => n,
                            v @ Val::Error(_) => return Ok(v),
                            _ => 0.0,
                        };
                    }
                    sum += product;
                }
                finite(sum)
            }
            "SUMIF" | "COUNTIF" => {
                let Ex::Area(over) = self.arg(args, 0)? else {
                    return Err(Unknown);
                };
                let over = *over;
                let want = self.one(self.arg(args, 1)?)?;
                let wanted = wanted(&want)?;
                let sums = match args.get(2) {
                    Some(Some(Ex::Area(a))) if name == "SUMIF" => *a,
                    None if args.len() == 2 => over,
                    _ => return Err(Unknown),
                };
                let mut n = 0.0;
                let cells = self.all(over)?;
                // `<>5` takes the empty cells too, which `all` leaves out.
                let (rows, cols) = (over.rows.1 - over.rows.0, over.cols.1 - over.cols.0);
                let blanks = wanted(&Val::Blank)?;
                if blanks && name == "COUNTIF" {
                    n += f64::from(rows + 1) * f64::from(cols + 1) - cells.len() as f64;
                } else if blanks {
                    let there: std::collections::HashSet<(u32, u32)> =
                        cells.iter().map(|(at, _)| *at).collect();
                    let beside = Area {
                        sheet: sums.sheet,
                        rows: (sums.rows.0, sums.rows.0 + rows),
                        cols: (sums.cols.0, sums.cols.0 + cols),
                    };
                    for ((r, c), v) in self.all(beside)? {
                        let at = (
                            over.rows.0 + (r - sums.rows.0),
                            over.cols.0 + (c - sums.cols.0),
                        );
                        match v {
                            _ if there.contains(&at) => {}
                            Val::Num(x) => n += x,
                            Val::Error(_) => return Ok(v),
                            _ => {}
                        }
                    }
                }
                for ((r, c), v) in cells {
                    if !wanted(&v)? {
                        continue;
                    }
                    if name == "COUNTIF" {
                        n += 1.0;
                        continue;
                    }
                    let at = (
                        sums.rows.0 + (r - over.rows.0),
                        sums.cols.0 + (c - over.cols.0),
                    );
                    match self.book.value(sums.sheet, at.0, at.1)? {
                        Val::Num(x) => n += x,
                        v @ Val::Error(_) => return Ok(v),
                        _ => {}
                    }
                }
                finite(n)
            }
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => {
                let n = got!(self.figure(args, 0));
                let places = got!(self.figure(args, 1));
                rounded(name, n, places)?
            }
            "INT" => finite(settled(got!(self.figure(args, 0))).floor()),
            "ABS" => finite(got!(self.figure(args, 0)).abs()),
            // `@` before a name or a cell.
            "_XLFN.SINGLE" => self.one(self.arg(args, 0)?)?,
            "MOD" => {
                let (n, by) = (got!(self.figure(args, 0)), got!(self.figure(args, 1)));
                if by == 0.0 {
                    error("#DIV/0!")
                } else if (n / by).abs() >= 1e12 {
                    // Too far apart for Excel, from a size on that differs by version.
                    return Err(Unknown);
                } else {
                    // What is left over, exactly, as Excel works it out (`MOD(1,0.1)` is
                    // not 0 there).
                    let left = n % by;
                    let other = left != 0.0 && (left < 0.0) != (by < 0.0);
                    finite(if other { left + by } else { left })
                }
            }
            "IF" => {
                let chosen = if got!(self.is_true(self.arg(args, 0)?)) {
                    1
                } else {
                    2
                };
                match args.get(chosen) {
                    // An empty cell chosen is still empty (`"비고: "&IF(1,C3)` has no 0
                    // after it); as the whole formula's result it shows as 0.
                    Some(Some(e)) => self.one(e)?,
                    Some(None) => Val::Num(0.0),
                    None => Val::Bool(chosen == 1),
                }
            }
            "IFERROR" | "IFNA" => {
                let v = self.one(self.arg(args, 0)?)?;
                let caught = match &v {
                    Val::Error(e) => name == "IFERROR" || e == "#N/A",
                    _ => false,
                };
                if caught {
                    match args.get(1) {
                        Some(Some(e)) => self.one(e)?,
                        Some(None) => Val::Num(0.0),
                        None => return Err(Unknown),
                    }
                } else {
                    v
                }
            }
            "AND" | "OR" => {
                let mut any = false;
                let mut all = true;
                let mut counted = false;
                for a in args {
                    let Some(e) = a else {
                        return Err(Unknown);
                    };
                    let values = match e {
                        Ex::Area(a) => self.all(*a)?.into_iter().map(|(_, v)| v).collect(),
                        e => vec![self.one(e)?],
                    };
                    for v in values {
                        let yes = match v {
                            Val::Num(n) => n != 0.0,
                            Val::Bool(b) => b,
                            // Words and empty cells are passed over.
                            Val::Text(_) | Val::Blank => continue,
                            Val::Error(_) => return Ok(v),
                        };
                        counted = true;
                        any |= yes;
                        all &= yes;
                    }
                }
                if !counted {
                    return Ok(error("#VALUE!"));
                }
                Val::Bool(if name == "AND" { all } else { any })
            }
            "NOT" => Val::Bool(!got!(self.is_true(self.arg(args, 0)?))),
            "ISNUMBER" => Val::Bool(matches!(self.one(self.arg(args, 0)?)?, Val::Num(_))),
            "ISTEXT" => Val::Bool(matches!(self.one(self.arg(args, 0)?)?, Val::Text(_))),
            "ISBLANK" => Val::Bool(self.one(self.arg(args, 0)?)? == Val::Blank),
            "ISERROR" => Val::Bool(matches!(self.one(self.arg(args, 0)?)?, Val::Error(_))),
            "N" => match self.one(self.arg(args, 0)?)? {
                Val::Num(n) => Val::Num(n),
                Val::Bool(b) => Val::Num(f64::from(u8::from(b))),
                e @ Val::Error(_) => e,
                _ => Val::Num(0.0),
            },
            "LEN" | "TRIM" => {
                let v = self.one(self.arg(args, 0)?)?;
                if matches!(v, Val::Error(_)) {
                    return Ok(v);
                }
                let words = self.words(&v)?;
                if name == "LEN" {
                    Val::Num(words.encode_utf16().count() as f64)
                } else {
                    let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
                    Val::Text(words.join(" "))
                }
            }
            "CONCATENATE" | "CONCAT" | "_XLFN.CONCAT" => {
                let mut out = String::new();
                for a in args {
                    let Some(e) = a else { continue };
                    let v = self.one(e)?;
                    if matches!(v, Val::Error(_)) {
                        return Ok(v);
                    }
                    out.push_str(&self.words(&v)?);
                }
                Val::Text(out)
            }
            "TODAY" if args.is_empty() => Val::Num(self.book.today()),
            _ => return Err(Unknown),
        })
    }
}

/// A cell's place (row, column) and what is in it.
type Placed = ((u32, u32), Val);
/// Whether a cell is one a condition counts.
type Wanted = Box<dyn Fn(&Val) -> Result<bool, Unknown>>;

/// A `SUMIF` condition (`"라떼"`, `">=10"`, 3) as a test of a cell.
fn wanted(want: &Val) -> Result<Wanted, Unknown> {
    let (op, want) = match want {
        Val::Text(t) => {
            let op = ["<=", ">=", "<>", "<", ">", "="]
                .into_iter()
                .find(|op| t.starts_with(op));
            let rest = &t[op.map_or(0, str::len)..];
            if rest.contains(['*', '?', '~']) || rest.is_empty() {
                return Err(Unknown);
            }
            let v = match rest.trim().parse::<f64>() {
                Ok(n) => Val::Num(n),
                Err(_) if rest.eq_ignore_ascii_case("true") => Val::Bool(true),
                Err(_) if rest.eq_ignore_ascii_case("false") => Val::Bool(false),
                Err(_) if rest.contains(|c: char| c.is_ascii_digit()) && op.is_some() => {
                    return Err(Unknown);
                }
                Err(_) => {
                    // `2026-12-22` finds the cells with that date.
                    number_in_words(rest)?;
                    Val::Text(rest.to_string())
                }
            };
            (op.unwrap_or("="), v)
        }
        Val::Num(_) | Val::Bool(_) => ("=", want.clone()),
        _ => return Err(Unknown),
    };
    Ok(Box::new(move |v: &Val| {
        // Words that are a number count as it for `=5`. `<>5` takes them as words, as
        // Excel does: a cell with the text "5" is counted by both.
        let read;
        let v = match (v, &want, op) {
            (Val::Text(t), Val::Num(_), "=") => match number_in_words(t)? {
                Some(n) => {
                    read = Val::Num(n);
                    &read
                }
                None => v,
            },
            _ => v,
        };
        // Only values of the condition's own kind are compared.
        let same = std::mem::discriminant(v) == std::mem::discriminant(&want);
        if op == "<>" {
            return Ok(!same || compared(v, &want).is_ne());
        }
        if !matches!(op, "=" | "<>") && !in_known_order(v, &want) {
            return Err(Unknown);
        }
        Ok(same
            && match op {
                "=" => compared(v, &want).is_eq(),
                "<" => compared(v, &want).is_lt(),
                ">" => compared(v, &want).is_gt(),
                "<=" => compared(v, &want).is_le(),
                _ => compared(v, &want).is_ge(),
            })
    }))
}

/// A formula's result on `sheet`; a formula naming an empty cell shows 0.
pub(crate) fn worked_out<B: Book>(
    formula: &str,
    sheet: usize,
    book: &mut B,
) -> Result<Val, Unknown> {
    let e = read(formula, sheet, book, 0)?;
    Ok(match (Calc { book }).one(&e)? {
        Val::Blank => Val::Num(0.0),
        v => v,
    })
}

/// The cells a formula names on the workbook's sheets, and whether its result can change
/// by something not seen here (a name, another workbook, today's date).
pub(crate) fn names_in<B: Book>(formula: &str, sheet: usize, book: &B) -> (Vec<Area>, bool) {
    named(formula, sheet, book, 0)
}

fn named<B: Book>(formula: &str, sheet: usize, book: &B, deep: usize) -> (Vec<Area>, bool) {
    let mut areas = Vec::new();
    let mut unseen = false;
    let parts = pieces(formula);
    for (i, p) in parts.iter().enumerate() {
        match &p.tok {
            Tok::Ref {
                outside: false,
                sheet: named,
                span,
            } => {
                let on = match named {
                    Some(n) => book.sheet(n),
                    None => Some(sheet),
                };
                match on {
                    Some(on) => areas.push(area(on, *span)),
                    None => unseen = true,
                }
            }
            Tok::Ref { .. } | Tok::Bracket | Tok::Other => unseen = true,
            Tok::Name(n) => {
                let called = matches!(parts.get(i + 1).map(|p| &p.tok), Some(Tok::Op("(")));
                let name = n.to_ascii_uppercase();
                if called {
                    unseen |= matches!(
                        name.as_str(),
                        "TODAY" | "NOW" | "RAND" | "RANDBETWEEN" | "INDIRECT" | "OFFSET" | "CELL"
                    );
                } else if name != "TRUE" && name != "FALSE" {
                    match book.name(n).filter(|_| deep < 4) {
                        Some(f) => {
                            let (more, not) = named(&f, sheet, book, deep + 1);
                            areas.extend(more);
                            unseen |= not;
                        }
                        None => unseen = true,
                    }
                }
            }
            _ => {}
        }
    }
    (areas, unseen)
}

/// Results by cell, for a workbook that keeps them as it goes.
pub(crate) type Results = HashMap<(usize, u32, u32), Result<Val, Unknown>>;

#[cfg(test)]
mod tests {
    use super::*;

    struct Cells {
        values: HashMap<(usize, u32, u32), Val>,
        formulas: HashMap<(usize, u32, u32), String>,
    }

    impl Book for Cells {
        fn sheet(&self, name: &str) -> Option<usize> {
            ["견적", "S 3"].iter().position(|n| *n == name)
        }
        fn name(&self, name: &str) -> Option<String> {
            // Each made of the next one twice.
            if let Some(n) = name.strip_prefix("겹_").and_then(|n| n.parse::<u32>().ok()) {
                return Some(match n {
                    30 => "1".to_string(),
                    n => format!("SUM(겹_{0},겹_{0})", n + 1),
                });
            }
            (name == "부가세율").then(|| "0.1".to_string())
        }
        fn cells(&mut self, a: Area) -> Option<Vec<(u32, u32)>> {
            let mut out: Vec<(u32, u32)> = self
                .values
                .keys()
                .chain(self.formulas.keys())
                .filter(|(s, r, c)| {
                    *s == a.sheet
                        && (a.rows.0..=a.rows.1).contains(r)
                        && (a.cols.0..=a.cols.1).contains(c)
                })
                .map(|(_, r, c)| (*r, *c))
                .collect();
            out.sort();
            Some(out)
        }
        fn value(&mut self, sheet: usize, row: u32, col: u32) -> Result<Val, Unknown> {
            if let Some(f) = self.formulas.get(&(sheet, row, col)).cloned() {
                return worked_out(&f, sheet, self);
            }
            Ok(self
                .values
                .get(&(sheet, row, col))
                .cloned()
                .unwrap_or(Val::Blank))
        }
        fn subtotal(&self, sheet: usize, row: u32, col: u32) -> bool {
            self.formulas
                .get(&(sheet, row, col))
                .is_some_and(|f| f.contains("SUBTOTAL("))
        }
        fn hides_rows(&self, _: usize) -> bool {
            false
        }
        fn today(&self) -> f64 {
            46378.0
        }
    }

    fn cells() -> Cells {
        let mut values = HashMap::new();
        // B, C: 2 × 4500, 1 × 5000, "미정" × 3000; D their products.
        for (r, b, c) in [(3, 2.0, 4500.0), (4, 1.0, 5000.0), (5, 0.0, 3000.0)] {
            values.insert((0, r, 2), Val::Num(b));
            values.insert((0, r, 3), Val::Num(c));
        }
        values.insert((0, 5, 2), Val::Text("미정".to_string()));
        values.insert((0, 3, 1), Val::Text("라떼".to_string()));
        values.insert((0, 4, 1), Val::Text("모카".to_string()));
        values.insert((1, 1, 1), Val::Num(7.0));
        let formulas = [
            ((0, 3, 4), "B3*C3"),
            ((0, 4, 4), "B4*C4"),
            ((0, 6, 4), "SUBTOTAL(9,D3:D5)"),
        ]
        .into_iter()
        .map(|(k, f)| (k, f.to_string()))
        .collect();
        Cells { values, formulas }
    }

    /// B19: thirty names, each made of the next one twice, are a billion parts: left to Excel.
    #[test]
    fn names_that_double_are_given_up() {
        let start = std::time::Instant::now();
        assert_eq!(worked_out("겹_1", 0, &mut cells()), Err(Unknown));
        assert_eq!(worked_out("겹_27", 0, &mut cells()), Ok(Val::Num(8.0)));
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    /// Results as Excel 16 gives them for the same cells (checked against it 12-22).
    #[test]
    fn formulas_come_out_as_excel_has_them() {
        let num = |n: f64| Ok(Val::Num(n));
        let text = |t: &str| Ok(Val::Text(t.to_string()));
        let err = |e: &str| Ok(Val::Error(e.to_string()));
        for (f, want) in [
            ("B3*C3", num(9000.0)),
            ("SUM(D3:D5)", num(14_000.0)),
            ("SUM(D3:D6)", num(28_000.0)),
            ("SUBTOTAL(9,D3:D6)", num(14_000.0)),
            ("SUM(D3:D5)*부가세율", num(1_400.0)),
            ("ROUND(SUM(D3:D5)*10%,0)+D4", num(6_400.0)),
            ("ROUND(2.675,2)", num(2.68)),
            ("ROUND(-2.5,0)", num(-3.0)),
            ("ROUND(12345,-2)", num(12_300.0)),
            ("ROUNDDOWN(14999/10,-1)", num(1_490.0)),
            ("ROUNDUP(1.01,0)", num(2.0)),
            ("INT(-1.5)", num(-2.0)),
            ("MOD(-3,2)", num(1.0)),
            ("-2^2", num(4.0)),
            ("2+3*4^2", num(50.0)),
            ("SUMPRODUCT(B3:B5,C3:C5)", num(14_000.0)),
            ("COUNT(B3:B5)", num(2.0)),
            ("COUNTA(B3:B6)", num(3.0)),
            ("COUNTBLANK(B3:B6)", num(1.0)),
            ("AVERAGE(C3:C5)", num(12_500.0 / 3.0)),
            ("MAX(C3:C5)-MIN(C3:C5)", num(2_000.0)),
            ("SUMIF(A3:A5,\"라떼\",C3:C5)", num(4_500.0)),
            ("COUNTIF(C3:C5,\">=4500\")", num(2.0)),
            ("B5*C5", err("#VALUE!")),
            ("IFERROR(B5*C5,0)", num(0.0)),
            ("1/Z9", err("#DIV/0!")),
            ("Z9", num(0.0)),
            ("IF(D3>1000,\"큰 금액\",\"\")", text("큰 금액")),
            ("IF(Z9=\"\",\"\",Z9*2)", text("")),
            (
                "\"합계 \"&TRIM(\" a  b \")&\" \"&0.1+0.2",
                text("합계 a b 0.3"),
            ),
            ("SUM(C:C)-SUM(3:3)", num(-1_002.0)),
            ("\"합계 \"&(0.1+0.2)&\"원\"", text("합계 0.3원")),
            ("A3&\" \"\"\"&B3&\"\"\"\"", text("라떼 \"2\"")),
            ("'S 3'!A1+견적!B3", num(9.0)),
            (
                "AND(B3=2,NOT(ISBLANK(B3)),A3<>\"모카\")",
                Ok(Val::Bool(true)),
            ),
            ("0.1+0.2=0.3", Ok(Val::Bool(true))),
            ("TODAY()+1", num(46_379.0)),
            // Not worked out: said so, never guessed.
            ("VLOOKUP(A3,A3:C5,3,FALSE)", Err(Unknown)),
            ("TEXT(B3,\"0.0\")", Err(Unknown)),
            ("SUM(D3:D5", Err(Unknown)),
            ("B3:B5*2", Err(Unknown)),
            ("[1]Sheet1!A1+1", Err(Unknown)),
            ("SUM(표1[금액])", Err(Unknown)),
            ("\"1,000\"+1", Err(Unknown)),
        ] {
            assert_eq!(worked_out(f, 0, &mut cells()), want, "{f}");
        }
        // No depth of parentheses runs it out of stack.
        let deep = format!("{}1{}", "(".repeat(5_000), ")".repeat(5_000));
        assert_eq!(worked_out(&deep, 0, &mut cells()), Err(Unknown));
        for sign in ["-", "+"] {
            let long = format!("{}1", sign.repeat(100_000));
            assert_eq!(worked_out(&long, 0, &mut cells()), num(1.0));
        }
        let long = format!("1{}", "+1".repeat(100_000));
        assert_eq!(worked_out(&long, 0, &mut cells()), Err(Unknown));
        let long = format!("1{}", "+1".repeat(300));
        assert_eq!(worked_out(&long, 0, &mut cells()), num(301.0));
    }

    /// Rows put in under row 3 for five items: what is below moves, a range over the
    /// items' row goes on to the last item, an item's own range does not.
    #[test]
    fn references_follow_rows_put_in() {
        let rows = Rows {
            at: 4,
            count: 2,
            row: 3,
            last: 7,
        };
        let all = |f: &str| grown(f, true, "견적", &rows, Reach::All);
        assert_eq!(all("SUM(D3:D6)"), "SUM(D3:D8)");
        assert_eq!(all("SUM(D3:D3)"), "SUM(D3:D7)");
        assert_eq!(all("SUM(D3)"), "SUM(D3:D7)");
        assert_eq!(all("SUBTOTAL(9, $D$3 )"), "SUBTOTAL(9, $D$3:$D$7 )");
        assert_eq!(all("SUM(D2:D4)*D7+D3"), "SUM(D2:D7)*D9+D3");
        assert_eq!(all("ROUND(D3,0)"), "ROUND(D3,0)");
        assert_eq!(all("D7&\" D7 \"&LOG10(D2)"), "D9&\" D7 \"&LOG10(D2)");
        assert_eq!(all("견적!D7+'S 3'!D7"), "견적!D9+'S 3'!D7");
        assert_eq!(all("SUM(D:D)+SUM($1:$5)"), "SUM(D:D)+SUM($1:$7)");
        assert_eq!(all("표1[[#Totals],[D7]]"), "표1[[#Totals],[D7]]");
        assert_eq!(all("D1048576"), "#REF!");
        assert_eq!(all("SUM(D3:D1048576)"), "SUM(D3:D1048576)");
        // One of a list over the items: the form's own rows for them are places. Here the
        // form had rows 3 to 5 for five items.
        let list = |f: &str| grown(f, false, "견적", &rows, Reach::Listed);
        assert_eq!(list("견적!A3"), "견적!A3");
        assert_eq!(list("견적!A5&견적!B6"), "견적!A5&견적!B8");
        assert_eq!(list("SUM(견적!B4:D4)"), "SUM(견적!B4:D4)");
        let other = |f: &str| grown(f, false, "견적", &rows, Reach::All);
        assert_eq!(other("견적!$D$7+D7"), "견적!$D$9+D7");
        assert_eq!(other("'견적'!$A$1:$D$3"), "'견적'!$A$1:$D$7");
        assert_eq!(other("[1]견적!D7"), "[1]견적!D7");
        let item = |f: &str| grown(f, true, "견적", &rows, Reach::Fixed);
        assert_eq!(
            item("SUM(B3:C3)/SUM($D$3:$D$3)"),
            "SUM(B3:C3)/SUM($D$3:$D$7)"
        );
        assert_eq!(item("SUM($D$3:D3)"), "SUM($D$3:D3)");
        // Enough empty rows, none put in: a total short of the items still goes on.
        let none = Rows {
            at: 4,
            count: 0,
            row: 3,
            last: 7,
        };
        assert_eq!(
            grown("SUM(D3:D5)+D7", true, "견적", &none, Reach::All),
            "SUM(D3:D7)+D7"
        );
    }

    #[test]
    fn formulas_move_with_their_row_only() {
        let none = |_: u32| false;
        assert_eq!(
            moved_refs("B3*C3+$D$3+E$3+F2+LOG10(B3)+'S 3'!A3", 3, 4, none),
            "B4*C4+$D$3+E$3+F2+LOG10(B4)+'S 3'!A4"
        );
        assert_eq!(
            moved_refs("IF(A3=\"B3\",1,0)", 3, 9, none),
            "IF(A9=\"B3\",1,0)"
        );
        // The row above, in a column of the items' (F) and in another (E, a rate), and on
        // another sheet.
        assert_eq!(
            moved_refs("F2+D3*E2-F$2+'S 3'!F2", 3, 5, |c| c == 6),
            "F4+D5*E2-F$2+'S 3'!F2"
        );
        assert_eq!(shared_from("B3*$C$3+A1", 2, 1), "C5*$C$3+B3");
        assert_eq!(
            shared_from("SUMIF($A:$A,$F3,C:C)+SUM(1:$2)", 1, 1),
            "SUMIF($A:$A,$F4,D:D)+SUM(2:$2)"
        );
        assert_eq!(shared_from("A1+1", -1, 0), "#REF!+1");
        assert_eq!(cell_ref("AB12"), Some((28, 12)));
        assert_eq!(cell_ref("AB"), None);
        assert_eq!(col_name(28), "AB");
        assert_eq!(col_name(16_384), "XFD");
    }

    /// Formulas on one sheet with the results Excel 365 gave for them (12-22, V6).
    #[test]
    fn formulas_give_what_excel_gave() {
        let (cells, formulas) = include_str!("excel_answers.txt")
            .split_once("\n# Formulas")
            .unwrap();
        let mut values = HashMap::new();
        for l in cells.lines().skip(1) {
            let p: Vec<&str> = l.split('\t').collect();
            let (c, r) = cell_ref(p[0]).unwrap();
            let v = match p[1] {
                "n" => Val::Num(p[2].parse().unwrap()),
                "t" | "f" => Val::Text(p[2].to_string()),
                "b" => Val::Bool(p[2] == "True"),
                _ => Val::Error(p[2].to_string()),
            };
            values.insert((0, r, c), v);
        }
        let mut book = Cells {
            values,
            formulas: HashMap::new(),
        };
        let mut wrong = Vec::new();
        let mut seen = 0;
        for l in formulas.lines().skip(1) {
            let (f, want) = l.split_once('\t').unwrap();
            seen += 1;
            let got = worked_out(f, 0, &mut book);
            let same = match (&got, want.split_at(2)) {
                (Ok(Val::Num(n)), ("N ", w)) => {
                    let w: f64 = w.parse().unwrap();
                    (n - w).abs() <= 1e-9 * w.abs().max(1e-3)
                }
                (Ok(Val::Text(t)), ("T ", w)) | (Ok(Val::Error(t)), ("E ", w)) => t == w,
                (Ok(Val::Bool(b)), ("B ", w)) => b.to_string() == w,
                _ => false,
            };
            if !same {
                wrong.push(format!("{f}: {got:?}, Excel {want}"));
            }
        }
        assert!(seen > 600, "{seen}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
