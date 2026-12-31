//! Markdown on the canvas: a text box's words (a memo's, when asked) shown as the headings,
//! lists, tables, links and code they are written as, while they are not being typed in.
//!
//! Read a line at a time, and a line stays a line: text with no Markdown in it looks as it
//! does in the box it is typed in, and each line keeps the side it was put on. Every piece
//! drawn knows where in the text it came from, so a click puts the cursor where it was made.
//! Only the lines in sight are laid out, for text has no limit on its length.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use eframe::egui::{self, Color32, FontFamily, Pos2, Rect, TextFormat, Vec2, text::LayoutJob};

use crate::node::TextAlign;

/// How a run of letters is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct How {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

/// A run of letters written one way: where they are in the text.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    src: Range<usize>,
    how: How,
    link: Option<Arc<str>>,
    /// `<br>`: shown as a new line, whatever it covers.
    brk: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Left,
    Center,
    Right,
}

/// What stands before a list's line.
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Dot,
    /// As it was typed ("3.", "3)").
    Number(Range<usize>),
    /// A box to tick, and where the letter that says so is.
    Check {
        done: bool,
        at: usize,
    },
}

#[derive(Clone, Debug)]
enum Kind {
    Text(Vec<Span>),
    Head(u8, Vec<Span>),
    Item {
        depth: usize,
        mark: Mark,
        spans: Vec<Span>,
    },
    Rule,
    /// A line of a code block.
    Code {
        first: bool,
        last: bool,
    },
    Row {
        table: Rc<Table>,
        cells: Vec<Vec<Span>>,
        head: bool,
    },
}

/// What a table's rows have in common.
#[derive(Debug, Default)]
struct Table {
    sides: Vec<Side>,
    /// By column, the cells that look the widest: a column is as wide as its widest words.
    widest: Vec<Vec<Vec<Span>>>,
    /// The columns' widths as last worked out, and for what (letter size, room).
    widths: RefCell<([f32; 2], Vec<f32>)>,
}

/// A line of the text as it is shown.
#[derive(Clone, Debug)]
struct Block {
    /// Its words in the text, without what a quote puts before them.
    src: Range<usize>,
    /// Which line of the text it is.
    line: usize,
    /// How many quotes it is inside of.
    quote: usize,
    kind: Kind,
}

impl Block {
    fn spans(&self) -> impl Iterator<Item = &Span> {
        let (one, many): (&[Span], &[Vec<Span>]) = match &self.kind {
            Kind::Text(s) | Kind::Head(_, s) | Kind::Item { spans: s, .. } => (s, &[]),
            Kind::Row { cells, .. } => (&[], cells),
            Kind::Rule | Kind::Code { .. } => (&[], &[]),
        };
        one.iter().chain(many.iter().flatten())
    }
}

// ---- reading ----

/// Whether `text` opens in a browser or a mail program, and nothing else.
fn web(url: &str) -> bool {
    let has = |scheme: &str| {
        url.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme) && url.len() > scheme.len())
    };
    has("https://") || has("http://") || has("mailto:")
}

/// Letters inside a line: emphasis, code, links.
struct Inline<'a> {
    text: &'a str,
    /// The line's `code`, with its marks, and how many marks are on each side.
    codes: Vec<(Range<usize>, usize)>,
    out: Vec<Span>,
}

/// How much of a line is looked through for the end of a link's words.
const LINK_REACH: usize = 2_000;

impl<'a> Inline<'a> {
    fn read(text: &'a str, range: Range<usize>) -> Vec<Span> {
        let mut line = Inline {
            text,
            codes: codes_in(text, range.clone()),
            out: Vec::new(),
        };
        line.run(range, How::default(), None, 0);
        line.out
    }

    fn byte(&self, at: usize) -> u8 {
        self.text.as_bytes().get(at).copied().unwrap_or(0)
    }

    /// How many of the letter at `at` stand in a row.
    fn len_of_run(&self, at: usize, end: usize) -> usize {
        let c = self.byte(at);
        self.text.as_bytes()[at..end]
            .iter()
            .take_while(|b| **b == c)
            .count()
    }

    fn code_at(&self, at: usize) -> Option<&(Range<usize>, usize)> {
        let i = self
            .codes
            .binary_search_by_key(&at, |(r, _)| r.start)
            .ok()?;
        self.codes.get(i)
    }

    /// Whether the backslash at `i` is one of a Windows path (`\\server\share`, `C:\[2026]`):
    /// it is a letter there, not a mark before one.
    fn in_path(&self, i: usize) -> bool {
        // As long as a path can be: a page of backslashes is not gone over for each of them.
        let bytes = self.text.as_bytes();
        let from = i.saturating_sub(260);
        let word = bytes[from..i].iter().rposition(|b| b.is_ascii_whitespace());
        let mut at = word.map_or(from, |w| from + w + 1);
        while at < i && matches!(bytes[at], b'"' | b'\'' | b'(' | b'[' | b'<' | b'*' | b'_') {
            at += 1;
        }
        match &bytes[at..] {
            [d, b':', b'\\', ..] if d.is_ascii_alphabetic() => at + 1 < i,
            [b'\\', b'\\', rest @ ..] => {
                let name = rest
                    .iter()
                    .take(260)
                    .position(|b| *b == b'\\' || b.is_ascii_whitespace());
                let name = name.filter(|n| *n > 0 && rest[*n] == b'\\');
                name.is_some_and(|n| {
                    rest[..n].iter().all(|b| {
                        !b.is_ascii_punctuation() || matches!(b, b'-' | b'_' | b'.' | b'$')
                    })
                })
            }
            _ => false,
        }
    }

    fn push(&mut self, src: Range<usize>, how: How, link: Option<&Arc<str>>) {
        if !src.is_empty() {
            self.out.push(Span {
                src,
                how,
                link: link.cloned(),
                brk: false,
            });
        }
    }

    fn run(&mut self, range: Range<usize>, how: How, link: Option<&Arc<str>>, depth: usize) {
        let end = range.end;
        // Words from here on are not yet given out.
        let mut from = range.start;
        let mut i = range.start;
        // Marks found to have no end in this range: not looked for again (a line of
        // "*a *a *a …" took the square of its length).
        let mut none = [false; 16];
        while i < end {
            match self.byte(i) {
                b'\\'
                    if i + 1 < end
                        && self.byte(i + 1).is_ascii_punctuation()
                        && !self.in_path(i) =>
                {
                    self.push(from..i, how, link);
                    from = i + 1;
                    i += 2;
                }
                b'`' => {
                    let code = self.code_at(i).filter(|(r, _)| r.end <= end).cloned();
                    let Some((all, marks)) = code else {
                        i += self.len_of_run(i, end);
                        continue;
                    };
                    self.push(from..i, how, link);
                    let mut inner = all.start + marks..all.end - marks;
                    let words = &self.text[inner.clone()];
                    // "`` `a` ``": a space on both sides is there to keep the marks apart.
                    if words.len() > 2
                        && words.starts_with(' ')
                        && words.ends_with(' ')
                        && !words.trim().is_empty()
                    {
                        inner = inner.start + 1..inner.end - 1;
                    }
                    self.push(inner, How { code: true, ..how }, link);
                    i = all.end;
                    from = i;
                }
                b'[' | b'!' if link.is_none() && depth < 16 => {
                    let open = i + usize::from(self.byte(i) == b'!');
                    let Some((words, url, after)) = self.link(open, end) else {
                        i += 1;
                        continue;
                    };
                    self.push(from..i, how, None);
                    let target: Arc<str> = {
                        let url = &self.text[url.clone()];
                        if url.starts_with("www.") {
                            format!("https://{url}").into()
                        } else {
                            url.into()
                        }
                    };
                    if self.text[words.clone()].trim().is_empty() {
                        self.push(url, how, Some(&target));
                    } else {
                        self.run(words, how, Some(&target), depth + 1);
                    }
                    i = after;
                    from = i;
                }
                b'<' => {
                    let rest = &self.text[i + 1..end];
                    let close = rest.bytes().take(LINK_REACH).position(|b| b == b'>');
                    let Some(inner) = close.map(|n| i + 1..i + 1 + n) else {
                        i += 1;
                        continue;
                    };
                    let words = &self.text[inner.clone()];
                    if words
                        .trim_end_matches('/')
                        .trim_end()
                        .eq_ignore_ascii_case("br")
                    {
                        self.push(from..i, how, link);
                        self.out.push(Span {
                            src: i..inner.end + 1,
                            how,
                            link: None,
                            brk: true,
                        });
                    } else if web(words) && !words.contains(char::is_whitespace) && link.is_none() {
                        self.push(from..i, how, None);
                        let target: Arc<str> = words.into();
                        self.push(inner.clone(), how, Some(&target));
                    } else {
                        i += 1;
                        continue;
                    }
                    i = inner.end + 1;
                    from = i;
                }
                b'h' | b'H' if link.is_none() => {
                    let before = self.text[range.start..i].chars().next_back();
                    let word = before.is_some_and(|c| c.is_ascii_alphanumeric());
                    match self.bare_url(i, end).filter(|_| !word) {
                        Some(to) => {
                            self.push(from..i, how, None);
                            let target: Arc<str> = self.text[i..to].into();
                            self.push(i..to, how, Some(&target));
                            i = to;
                            from = i;
                        }
                        None => i += 1,
                    }
                }
                c @ (b'*' | b'_' | b'~') => {
                    let len = self.len_of_run(i, end);
                    let wants: &[usize] = match (c, len) {
                        (b'~', 2) => &[2],
                        (b'~', _) => &[],
                        (_, 1) => &[1],
                        (_, 2) => &[2],
                        (_, 3) => &[3, 1, 2],
                        _ => &[],
                    };
                    let before = self.text[range.start..i].chars().next_back();
                    let after = self.text[i + len..end].chars().next();
                    let found = wants.iter().copied().find_map(|want| {
                        let slot = usize::from(c == b'_') * 4 + usize::from(c == b'~') * 8 + want;
                        // "2*3" and "my_var" are not emphasis; Hangul up against a mark is.
                        let inside = (want == 1 || c == b'_')
                            && before.is_some_and(|c| c.is_ascii_alphanumeric());
                        let digits = before.is_some_and(|c| c.is_ascii_digit())
                            && after.is_some_and(|c| c.is_ascii_digit());
                        if inside
                            || digits
                            || none[slot]
                            || depth >= 16
                            || after.is_none_or(char::is_whitespace)
                        {
                            return None;
                        }
                        let close = self.close_of(c, want, i + len, end);
                        none[slot] = close.is_none();
                        close.map(|close| (want, close))
                    });
                    let Some((want, close)) = found else {
                        i += len;
                        continue;
                    };
                    self.push(from..i, how, link);
                    let inner = How {
                        bold: how.bold || c != b'~' && want >= 2,
                        italic: how.italic || c != b'~' && want != 2,
                        strike: how.strike || c == b'~',
                        ..how
                    };
                    self.run(i + want..close, inner, link, depth + 1);
                    i = close + want;
                    from = i;
                }
                _ => i += 1,
            }
        }
        self.push(from..end, how, link);
    }

    /// Where the `want` marks `c` that end what they began before `from` are.
    fn close_of(&self, c: u8, want: usize, from: usize, end: usize) -> Option<usize> {
        let mut i = from;
        while i < end {
            let b = self.byte(i);
            if b == b'\\' {
                i += 2;
            } else if b == b'`' {
                i = match self.code_at(i) {
                    Some((r, _)) => r.end,
                    None => i + self.len_of_run(i, end),
                };
            } else if b == c {
                let len = self.len_of_run(i, end);
                let before = self.text[from..i].chars().next_back();
                let after = self.text[i + len..end].chars().next();
                let fits = len >= want && !(want == 1 && len == 2);
                let ends = before.is_some_and(|c| !c.is_whitespace());
                let inside =
                    (want == 1 || c == b'_') && after.is_some_and(|c| c.is_ascii_alphanumeric());
                if fits && ends && !inside {
                    return Some(i + len - want);
                }
                i += len;
            } else {
                i += 1;
            }
        }
        None
    }

    /// `[words](url)` that starts at `open`: its words, its url and where it ends. Only one
    /// that can be opened: "[서울](본사)" is just words.
    fn link(&self, open: usize, end: usize) -> Option<(Range<usize>, Range<usize>, usize)> {
        if self.byte(open) != b'[' {
            return None;
        }
        let to = end.min(open + LINK_REACH);
        let mut deep = 0;
        let mut i = open;
        let close = loop {
            if i >= to {
                return None;
            }
            match self.byte(i) {
                b'\\' => i += 1,
                b'`' => {
                    if let Some((r, _)) = self.code_at(i) {
                        i = r.end - 1;
                    }
                }
                b'[' => deep += 1,
                b']' => {
                    deep -= 1;
                    if deep == 0 {
                        break i;
                    }
                }
                _ => {}
            }
            i += 1;
        };
        if close + 1 >= end || self.byte(close + 1) != b'(' {
            return None;
        }
        let start = close + 2;
        let mut deep = 1;
        let mut stop = None;
        let mut i = start;
        let to = end.min(start + LINK_REACH * 2);
        // The url runs to a space (a title may follow) or the bracket that ends it.
        while i < to {
            match self.byte(i) {
                b'(' => deep += 1,
                b')' => {
                    deep -= 1;
                    if deep == 0 {
                        break;
                    }
                }
                b' ' | b'\t' if stop.is_none() => {
                    stop = Some(i);
                }
                _ => {}
            }
            i += 1;
        }
        if deep != 0 {
            return None;
        }
        let url = start..stop.unwrap_or(i);
        let title = self.text[url.end..i].trim();
        let quoted = title.len() >= 2 && title.starts_with(['"', '\'']);
        let words = &self.text[url.clone()];
        let good = web(words) || words.starts_with("www.") && words.len() > 4;
        (good && (title.is_empty() || quoted)).then_some((open + 1..close, url, i + 1))
    }

    /// Where the address that starts at `at` ends.
    fn bare_url(&self, at: usize, end: usize) -> Option<usize> {
        let rest = &self.text[at..end];
        let scheme = ["https://", "http://"].into_iter().find(|s| {
            rest.get(..s.len())
                .is_some_and(|r| r.eq_ignore_ascii_case(s))
        })?;
        let mut to = 0;
        let mut before = ' ';
        for (i, c) in rest.char_indices() {
            // "naver.com에서": what is said about an address is not part of it, but
            // "/wiki/한국" is.
            let foreign = !c.is_ascii()
                && before.is_ascii()
                && !matches!(before, '/' | '=' | '-' | '_' | '%');
            if c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`') || foreign {
                break;
            }
            before = c;
            to = i + c.len_utf8();
        }
        // The mark that ends the sentence is not the address's, nor a bracket around it.
        loop {
            let url = &rest[..to];
            let last = url.chars().next_back()?;
            let loose = match last {
                ')' => url.matches(')').count() > url.matches('(').count(),
                ']' => url.matches(']').count() > url.matches('[').count(),
                c => matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '~'),
            };
            if !loose {
                break;
            }
            to -= last.len_utf8();
        }
        (to > scheme.len()).then_some(at + to)
    }
}

/// The `code` in a line, with its marks.
fn codes_in(text: &str, range: Range<usize>) -> Vec<(Range<usize>, usize)> {
    let bytes = text.as_bytes();
    // The runs of marks first: each looks for the next of its length.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = range.start;
    while i < range.end {
        match bytes[i] {
            // Inside code nothing is escaped, but an escaped mark does not begin any.
            b'\\' if i + 1 < range.end && bytes[i + 1] == b'`' => i += 2,
            b'`' => {
                let len = bytes[i..range.end]
                    .iter()
                    .take_while(|b| **b == b'`')
                    .count();
                runs.push((i, len));
                i += len;
            }
            _ => i += 1,
        }
    }
    let mut next: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for (k, (_, len)) in runs.iter().enumerate().rev() {
        next.entry(*len).or_default().push(k);
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k < runs.len() {
        let (at, len) = runs[k];
        let same = next.get_mut(&len);
        let to = same.and_then(|same| {
            while same.last().is_some_and(|j| *j <= k) {
                same.pop();
            }
            same.last().copied()
        });
        match to {
            Some(j) => {
                out.push((at..runs[j].0 + len, len));
                k = j + 1;
            }
            None => k += 1,
        }
    }
    out
}

/// The cells of a table's line: between the bars that are not escaped or in code.
fn cells_of(text: &str, line: Range<usize>) -> Vec<Range<usize>> {
    let codes = codes_in(text, line.clone());
    let bytes = text.as_bytes();
    let mut bars = Vec::new();
    let mut i = line.start;
    let mut code = codes.iter().peekable();
    while i < line.end {
        while code.peek().is_some_and(|(r, _)| r.start < i) {
            code.next();
        }
        if let Some((r, _)) = code.peek().filter(|(r, _)| r.start == i) {
            i = r.end;
            continue;
        }
        match bytes[i] {
            b'\\' => i += 2,
            b'|' => {
                bars.push(i);
                i += 1;
            }
            _ => i += 1,
        }
    }
    let trim = |r: Range<usize>| {
        let words = &text[r.clone()];
        let from = r.start + (words.len() - words.trim_start().len());
        from..from + words.trim().len()
    };
    let all = trim(line);
    let mut cells = Vec::with_capacity(bars.len() + 1);
    let mut from = all.start;
    for bar in bars {
        if bar != all.start {
            cells.push(trim(from..bar));
        }
        from = bar + 1;
    }
    if from < all.end {
        cells.push(trim(from..all.end));
    }
    cells
}

/// A table's second line ("|---|:--:|"): the side each column is on.
fn sides_of(text: &str, line: Range<usize>) -> Option<Vec<Side>> {
    let words = &text[line.clone()];
    let only = |c: char| matches!(c, '|' | '-' | ':' | ' ' | '\t');
    if !words.contains('|') || !words.contains('-') || !words.chars().all(only) {
        return None;
    }
    cells_of(text, line)
        .into_iter()
        .map(|cell| {
            let cell = &text[cell];
            let bare = cell.strip_prefix(':').unwrap_or(cell);
            let bare = bare.strip_suffix(':').unwrap_or(bare);
            let dashes = !bare.is_empty() && bare.bytes().all(|b| b == b'-');
            dashes.then(|| match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Side::Center,
                (false, true) => Side::Right,
                _ => Side::Left,
            })
        })
        .collect()
}

/// How far in a line's words start (a tab is four), and how many bytes that is.
fn indent(words: &str) -> (usize, usize) {
    let mut wide = 0;
    let mut bytes = 0;
    for b in words.bytes() {
        match b {
            b' ' => wide += 1,
            b'\t' => wide += 4,
            _ => break,
        }
        bytes += 1;
    }
    (wide, bytes)
}

/// "- ", "3. " and "- [x] " at the start of `words`: what they are, and their length.
fn list_mark(words: &str, at: usize) -> Option<(Mark, usize)> {
    let bytes = words.as_bytes();
    let gap = |from: usize| {
        let n = words[from..].len() - words[from..].trim_start_matches([' ', '\t']).len();
        (n > 0).then_some(from + n)
    };
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) {
        let to = gap(1)?;
        if words.len() == to {
            return None;
        }
        let rest = &bytes[to..];
        if rest.len() >= 3
            && rest[0] == b'['
            && matches!(rest[1], b' ' | b'x' | b'X')
            && rest[2] == b']'
            && let Some(after) = gap(to + 3).or((rest.len() == 3).then_some(to + 3))
        {
            let done = rest[1] != b' ';
            return Some((
                Mark::Check {
                    done,
                    at: at + to + 1,
                },
                after,
            ));
        }
        return Some((Mark::Dot, to));
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && matches!(bytes.get(digits), Some(b'.' | b')')) {
        let to = gap(digits + 1)?;
        return (to < words.len()).then_some((Mark::Number(at..at + digits + 1), to));
    }
    None
}

/// "---", "***", "___": a line across.
fn is_rule(words: &str) -> bool {
    let mut marks = words.bytes().filter(|b| !matches!(b, b' ' | b'\t'));
    let Some(first) = marks.next().filter(|b| matches!(b, b'-' | b'*' | b'_')) else {
        return false;
    };
    let mut n = 1;
    marks.all(|b| {
        n += 1;
        b == first
    }) && n >= 3
}

/// "```rust": how many marks, and which.
fn fence(words: &str) -> Option<(u8, usize)> {
    let words = words.trim_start();
    let c = *words
        .as_bytes()
        .first()
        .filter(|b| matches!(b, b'`' | b'~'))?;
    let n = words.bytes().take_while(|b| *b == c).count();
    // "```a```" on one line is code inside it.
    (n >= 3 && !(c == b'`' && words[n..].contains('`'))).then_some((c, n))
}

/// The text's lines as they are shown.
fn read(text: &str) -> Vec<Block> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    for part in text.split('\n') {
        let end = from + part.len();
        lines.push(from..end - usize::from(part.ends_with('\r')));
        from = end + 1;
    }
    let mut out: Vec<Block> = Vec::with_capacity(lines.len());
    // How far in the lists around the line are, outermost first.
    let mut lists: Vec<usize> = Vec::new();
    let mut n = 0;
    while n < lines.len() {
        let line = lines[n].clone();
        let (quote, src) = unquoted(text, line);
        let words = &text[src.clone()];
        let block = |kind| Block {
            src: src.clone(),
            line: n,
            quote,
            kind,
        };
        if let Some((c, len)) = fence(words) {
            let ends = |r: &Range<usize>| {
                let words = text[unquoted(text, r.clone()).1].trim();
                words.len() >= len && words.bytes().all(|b| b == c)
            };
            let inside = &lines[n + 1..];
            let to = inside.iter().position(ends).unwrap_or(inside.len());
            // In a list the code is as far in as its marks.
            let off = indent(words).1;
            for (k, r) in inside[..to].iter().enumerate() {
                let (_, r) = if quote > 0 {
                    unquoted(text, r.clone())
                } else {
                    (0, r.clone())
                };
                let bare = indent(&text[r.clone()]).1.min(off);
                out.push(Block {
                    src: r.start + bare..r.end,
                    line: n + 1 + k,
                    quote,
                    kind: Kind::Code {
                        first: k == 0,
                        last: k + 1 == to,
                    },
                });
            }
            n += to + 2;
            continue;
        }
        if words.contains('|')
            && let Some(under) = lines.get(n + 1)
            && let Some(sides) = sides_of(text, unquoted(text, under.clone()).1)
            && let head = cells_of(text, src.clone())
            && head.len() == sides.len()
        {
            let rows: Vec<(usize, Range<usize>)> = lines[n + 2..]
                .iter()
                .enumerate()
                .map(|(k, r)| (n + 2 + k, unquoted(text, r.clone()).1))
                .take_while(|(_, r)| text[r.clone()].contains('|'))
                .collect();
            let next = n + 2 + rows.len();
            table(text, (n, src.clone()), sides, rows, quote, &mut out);
            lists.clear();
            n = next;
            continue;
        }
        let (wide, off) = indent(words);
        let bare = &words[off..];
        let at = src.start + off;
        let hashes = bare.bytes().take_while(|b| *b == b'#').count();
        if bare.is_empty() {
            out.push(block(Kind::Text(Vec::new())));
        } else if is_rule(bare) {
            lists.clear();
            out.push(block(Kind::Rule));
        } else if (1..=6).contains(&hashes) && bare[hashes..].starts_with([' ', '\t']) {
            lists.clear();
            let title = bare[hashes..].trim();
            // "## Title ##"
            let open = title.trim_end_matches('#');
            let title = if open.is_empty() || open.ends_with([' ', '\t']) {
                open.trim_end()
            } else {
                title
            };
            let start = at + hashes + (bare.len() - hashes - bare[hashes..].trim_start().len());
            let spans = Inline::read(text, start..start + title.len());
            out.push(block(Kind::Head(hashes as u8, spans)));
        } else if let Some((mark, len)) = list_mark(bare, at) {
            while lists.last().is_some_and(|l| *l > wide) {
                lists.pop();
            }
            if lists.last().is_none_or(|l| wide >= l + 2) {
                lists.push(wide);
            }
            let spans = Inline::read(text, at + len..src.end);
            out.push(block(Kind::Item {
                depth: lists.len().clamp(1, 12) - 1,
                mark,
                spans,
            }));
        } else {
            if off == 0 {
                lists.clear();
            }
            // Spaces at its start stay, as in the box it is typed in.
            out.push(block(Kind::Text(Inline::read(text, src.clone()))));
        }
        n += 1;
    }
    out
}

/// How many quotes a line is in ("> "), and the line without their marks.
fn unquoted(text: &str, line: Range<usize>) -> (usize, Range<usize>) {
    let mut quote = 0;
    let mut at = line.start;
    loop {
        let rest = &text[at..line.end];
        let bare = rest.trim_start_matches(' ');
        // ">_<" is a face.
        let mark = rest.len() - bare.len() < 4
            && bare.starts_with('>')
            && (bare.len() == 1 || bare[1..].starts_with([' ', '>', '\t']));
        if !mark {
            return (quote, at..line.end);
        }
        quote += 1;
        at += rest.len() - bare.len() + 1;
        if text[at..line.end].starts_with(' ') {
            at += 1;
        }
    }
}

fn table(
    text: &str,
    head: (usize, Range<usize>),
    mut sides: Vec<Side>,
    rows: Vec<(usize, Range<usize>)>,
    quote: usize,
    out: &mut Vec<Block>,
) {
    /// How many cells of a column are laid out to find its width.
    const TRIED: usize = 3;
    let mut widest: Vec<Vec<(u32, Vec<Span>)>> = vec![Vec::new(); sides.len()];
    let mut read = Vec::with_capacity(rows.len() + 1);
    for (line, src) in std::iter::once(head).chain(rows) {
        let cells = cells_of(text, src.clone());
        // More cells than the first row has: a column of their own, not lost.
        if cells.len() > sides.len() {
            sides.resize(cells.len(), Side::Left);
            widest.resize(cells.len(), Vec::new());
        }
        let cells: Vec<Vec<Span>> = cells
            .into_iter()
            .enumerate()
            .map(|(c, cell)| {
                let about = crate::tableview::about_wide(&text[cell.clone()], 20_000);
                let spans = Inline::read(text, cell);
                let most = &mut widest[c];
                if most.len() < TRIED || about > most[TRIED - 1].0 {
                    let at = most.partition_point(|(w, _)| *w >= about);
                    most.insert(at, (about, spans.clone()));
                    most.truncate(TRIED);
                }
                spans
            })
            .collect();
        read.push((line, src, cells));
    }
    let table = Rc::new(Table {
        sides,
        widest: widest
            .into_iter()
            .map(|cells| cells.into_iter().map(|(_, spans)| spans).collect())
            .collect(),
        widths: RefCell::default(),
    });
    for (i, (line, src, cells)) in read.into_iter().enumerate() {
        out.push(Block {
            src,
            line,
            quote,
            kind: Kind::Row {
                table: Rc::clone(&table),
                cells,
                head: i == 0,
            },
        });
    }
}

// ---- laying out ----

/// How a note's words look at the zoom it is drawn at.
#[derive(Clone, PartialEq)]
pub(crate) struct Look {
    /// The letters', their colour with them.
    pub format: TextFormat,
    pub bold: bool,
    pub link: Color32,
    /// The room a line has.
    pub width: f32,
    /// The side of the lines, and those on a side of their own.
    pub align: TextAlign,
    pub lines: Vec<TextAlign>,
}

impl Look {
    fn px(&self) -> f32 {
        self.format.font_id.size
    }

    fn ink(&self, part: f32) -> Color32 {
        self.format.color.gamma_multiply(part)
    }

    fn side(&self, line: usize) -> TextAlign {
        self.lines.get(line).copied().unwrap_or(self.align)
    }
}

/// Where in the text the letters of a galley came from.
#[derive(Debug)]
struct From {
    /// The first letter, by its number in the galley, and where it is in the text.
    letter: usize,
    src: Range<usize>,
    brk: bool,
    link: Option<Arc<str>>,
}

/// Words with their place inside a block.
struct Piece {
    at: Vec2,
    galley: Arc<egui::Galley>,
    /// The bold letters of it alone, drawn over it again.
    bold: Option<Arc<egui::Galley>>,
    px: f32,
    from: Vec<From>,
}

enum Shape {
    /// Behind the words: code, a table's first row.
    Shade(Rect),
    Bar(Rect),
    Line(Pos2, Pos2),
    Dot(Pos2, f32, usize),
    Box {
        rect: Rect,
        done: bool,
        at: usize,
    },
}

#[derive(Default)]
struct Laid {
    height: f32,
    shapes: Vec<Shape>,
    pieces: Vec<Piece>,
}

/// The size of a heading's letters against the rest.
fn head_scale(level: u8) -> f32 {
    [1.7, 1.45, 1.25, 1.12, 1.0, 0.95][usize::from(level.clamp(1, 6)) - 1]
}

struct Layer<'a> {
    ui: &'a egui::Ui,
    text: &'a str,
    look: &'a Look,
}

impl Layer<'_> {
    fn row_h(&self) -> f32 {
        let font = &self.look.format.font_id;
        self.ui.fonts_mut(|f| f.row_height(font)).max(1.0)
    }

    /// `spans` laid out `width` wide with their left top at `at`.
    fn piece(
        &self,
        spans: &[Span],
        bold: bool,
        px: f32,
        at: Vec2,
        width: f32,
        side: Side,
    ) -> Piece {
        let mut job = LayoutJob::default();
        let mut over = LayoutJob::default();
        let mut any_bold = false;
        let mut from = Vec::with_capacity(spans.len());
        let mut letter = 0;
        for s in spans {
            let words = if s.brk {
                "\n"
            } else {
                &self.text[s.src.clone()]
            };
            let mut f = self.look.format.clone();
            f.font_id.size = px;
            f.italics |= s.how.italic;
            if s.link.is_some() {
                f.color = self.look.link;
            }
            let stroke = egui::Stroke::new((px / 14.0).max(1.0), f.color);
            if s.link.is_some() {
                f.underline = stroke;
            }
            if s.how.strike {
                f.strikethrough = stroke;
            }
            if s.how.code {
                f.font_id = egui::FontId::new(px * 0.94, FontFamily::Monospace);
                f.background = self.look.ink(0.10);
            }
            let thick = bold || self.look.bold || s.how.bold;
            any_bold |= thick;
            job.append(words, 0.0, f.clone());
            // Every letter keeps its place; only the bold ones are seen.
            if !thick {
                f.color = Color32::TRANSPARENT;
            }
            f.background = Color32::TRANSPARENT;
            f.underline = egui::Stroke::NONE;
            f.strikethrough = egui::Stroke::NONE;
            over.append(words, 0.0, f);
            from.push(From {
                letter,
                src: s.src.clone(),
                brk: s.brk,
                link: s.link.clone(),
            });
            letter += words.chars().count();
        }
        if spans.is_empty() {
            let mut f = self.look.format.clone();
            f.font_id.size = px;
            job.append("", 0.0, f);
        }
        let (halign, x) = match side {
            Side::Left => (egui::Align::LEFT, 0.0),
            Side::Center => (egui::Align::Center, width / 2.0),
            Side::Right => (egui::Align::RIGHT, width),
        };
        for job in [&mut job, &mut over] {
            job.halign = halign;
            job.wrap.max_width = width;
        }
        Piece {
            at: at + egui::vec2(x, 0.0),
            galley: self.ui.fonts_mut(|f| f.layout_job(job)),
            bold: any_bold.then(|| self.ui.fonts_mut(|f| f.layout_job(over))),
            px,
            from,
        }
    }

    /// The widths of a table's columns in `room`: their words', or less when they do not all
    /// fit (the narrow ones keep theirs, the others share what is left).
    fn widths(&self, table: &Table, room: f32) -> Vec<f32> {
        let px = self.look.px();
        let key = [px, room];
        {
            let kept = table.widths.borrow();
            if kept.0 == key && !kept.1.is_empty() {
                return kept.1.clone();
            }
        }
        let want: Vec<f32> = table
            .widest
            .iter()
            .map(|cells| {
                let words = cells.iter().map(|spans| {
                    let laid = self.piece(spans, true, px, Vec2::ZERO, f32::INFINITY, Side::Left);
                    laid.galley.size().x
                });
                words.fold(px, f32::max) + px * 1.3
            })
            .collect();
        let widths = shared_out(&want, room);
        *table.widths.borrow_mut() = (key, widths.clone());
        widths
    }

    fn block(&self, b: &Block, top: bool) -> Laid {
        let look = self.look;
        let (px, row_h) = (look.px(), self.row_h());
        let mut out = Laid::default();
        let step = px * 0.95;
        let left = b.quote as f32 * step;
        let room = (look.width - left).max(px);
        let side = match look.side(b.line) {
            TextAlign::Left => Side::Left,
            TextAlign::Center => Side::Center,
            TextAlign::Right => Side::Right,
        };
        match &b.kind {
            Kind::Text(spans) => {
                let p = self.piece(spans, false, px, egui::vec2(left, 0.0), room, side);
                out.height = p.galley.size().y.max(row_h);
                out.pieces.push(p);
            }
            Kind::Head(level, spans) => {
                let px = px * head_scale(*level);
                let gap = if top { 0.0 } else { px * 0.25 };
                let p = self.piece(spans, true, px, egui::vec2(left, gap), room, side);
                out.height = gap + p.galley.size().y.max(row_h) + px * 0.12;
                out.pieces.push(p);
            }
            Kind::Item { depth, mark, spans } => {
                let mut inside = left + *depth as f32 * px * 1.5 + px * 1.5;
                let number = match mark {
                    Mark::Number(src) => {
                        let span = Span {
                            src: src.clone(),
                            how: How::default(),
                            link: None,
                            brk: false,
                        };
                        let p =
                            self.piece(&[span], false, px, Vec2::ZERO, f32::INFINITY, Side::Left);
                        inside = inside
                            .max(left + *depth as f32 * px * 1.5 + p.galley.size().x + px * 0.35);
                        Some(p)
                    }
                    _ => None,
                };
                inside = inside.min((look.width - px * 2.0).max(left));
                let room = (look.width - inside).max(px);
                let p = self.piece(spans, false, px, egui::vec2(inside, 0.0), room, side);
                out.height = p.galley.size().y.max(row_h);
                // The mark is by the words wherever their side puts them.
                let start = p.galley.rows.first().map_or(0.0, |r| r.rect().min.x);
                let edge = p.at.x + if spans.is_empty() { 0.0 } else { start };
                let mid = row_h * 0.52;
                match mark {
                    Mark::Dot => out.shapes.push(Shape::Dot(
                        egui::pos2(edge - px * 0.75, mid),
                        (px * 0.19).max(1.0),
                        *depth,
                    )),
                    Mark::Check { done, at } => out.shapes.push(Shape::Box {
                        rect: Rect::from_center_size(
                            egui::pos2(edge - px * 0.8, mid),
                            Vec2::splat(px * 0.86),
                        ),
                        done: *done,
                        at: *at,
                    }),
                    Mark::Number(_) => {
                        if let Some(mut n) = number {
                            n.at = egui::vec2(edge - px * 0.35 - n.galley.size().x, 0.0);
                            out.pieces.push(n);
                        }
                    }
                }
                out.pieces.push(p);
            }
            Kind::Rule => {
                out.height = row_h;
                let y = row_h / 2.0;
                out.shapes
                    .push(Shape::Line(egui::pos2(left, y), egui::pos2(look.width, y)));
            }
            Kind::Code { first, last } => {
                let pad = px * 0.6;
                let above = if *first { px * 0.4 } else { 0.0 };
                let span = Span {
                    src: b.src.clone(),
                    how: How::default(),
                    link: None,
                    brk: false,
                };
                // Letters of one width on the shade the whole block has.
                let mono = Look {
                    format: TextFormat {
                        font_id: egui::FontId::new(px * 0.94, FontFamily::Monospace),
                        ..look.format.clone()
                    },
                    lines: Vec::new(),
                    ..*look
                };
                let layer = Layer {
                    ui: self.ui,
                    text: self.text,
                    look: &mono,
                };
                let spans = if b.src.is_empty() { vec![] } else { vec![span] };
                let at = egui::vec2(left + pad, above);
                let room = (room - pad * 2.0).max(px);
                let p = layer.piece(&spans, false, px * 0.94, at, room, Side::Left);
                let high = p.galley.size().y.max(layer.row_h());
                out.height = above + high + if *last { px * 0.4 } else { 0.0 };
                out.shapes.push(Shape::Shade(Rect::from_min_max(
                    egui::pos2(left, 0.0),
                    egui::pos2(look.width, out.height),
                )));
                out.pieces.push(p);
            }
            Kind::Row { table, cells, head } => {
                let widths = self.widths(table, room);
                let whole: f32 = widths.iter().sum();
                let mut x = left
                    + match side {
                        Side::Left => 0.0,
                        Side::Center => (room - whole).max(0.0) / 2.0,
                        Side::Right => (room - whole).max(0.0),
                    };
                let (from, end) = (x, x + whole);
                let pad = egui::vec2(px * 0.65, px * 0.28);
                let mut high = row_h;
                for (c, spans) in cells.iter().enumerate() {
                    let room = (widths[c] - pad.x * 2.0).max(1.0);
                    let at = egui::vec2(x + pad.x, pad.y);
                    let p = self.piece(spans, *head, px, at, room, table.sides[c]);
                    high = high.max(p.galley.size().y);
                    out.pieces.push(p);
                    x += widths[c];
                }
                out.height = high + pad.y * 2.0;
                let bottom = out.height;
                if *head {
                    out.shapes.push(Shape::Shade(Rect::from_min_max(
                        egui::pos2(from, 0.0),
                        egui::pos2(end, bottom),
                    )));
                    out.shapes
                        .push(Shape::Line(egui::pos2(from, 0.0), egui::pos2(end, 0.0)));
                }
                out.shapes.push(Shape::Line(
                    egui::pos2(from, bottom),
                    egui::pos2(end, bottom),
                ));
                let mut x = from;
                for w in std::iter::once(&0.0).chain(&widths) {
                    x += w;
                    out.shapes
                        .push(Shape::Line(egui::pos2(x, 0.0), egui::pos2(x, bottom)));
                }
            }
        }
        for q in 0..b.quote {
            let x = q as f32 * step + px * 0.1;
            let bar = egui::pos2(x + (px * 0.18).max(1.5), out.height);
            out.shapes
                .push(Shape::Bar(Rect::from_min_max(egui::pos2(x, 0.0), bar)));
        }
        out
    }

    /// About how high a block is, without laying it out.
    fn guess(&self, b: &Block) -> f32 {
        let (px, row_h) = (self.look.px(), self.row_h());
        let mut letters = 0;
        for line in self.text[b.src.clone()].split("<br>") {
            letters += crate::tableview::about_wide(line, u32::MAX / 4);
        }
        let scale = match &b.kind {
            Kind::Head(level, _) => head_scale(*level),
            _ => 1.0,
        };
        let cols = match &b.kind {
            Kind::Row { cells, .. } => cells.len().max(1) as f32,
            _ => 1.0,
        };
        let wide = letters as f32 / 100.0 * px * scale;
        let rows = (wide / cols / (self.look.width / cols).max(px))
            .ceil()
            .max(1.0);
        let extra = match &b.kind {
            Kind::Row { .. } | Kind::Head(..) => px * 0.5,
            _ => 0.0,
        };
        rows * row_h * scale + extra
    }
}

/// Columns that want `want` in `room`: as wide as they want if they fit; else the narrow ones
/// are, and the others share the rest alike.
fn shared_out(want: &[f32], room: f32) -> Vec<f32> {
    if want.iter().sum::<f32>() <= room || want.is_empty() {
        return want.to_vec();
    }
    let mut order: Vec<usize> = (0..want.len()).collect();
    order.sort_by(|a, b| want[*a].total_cmp(&want[*b]));
    let mut out = vec![0.0; want.len()];
    let (mut left, mut many) = (room, want.len() as f32);
    for c in order {
        out[c] = want[c].min(left / many);
        left -= out[c];
        many -= 1.0;
    }
    out
}

// ---- a note's words, kept from frame to frame ----

/// What is under the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Spot {
    /// The place in the text a click there puts the cursor (bytes).
    pub at: usize,
    pub link: Option<Arc<str>>,
    /// The box to tick there: where the letter that says it is ticked is.
    pub check: Option<usize>,
}

/// A note's text as it was last shown.
#[derive(Default)]
pub(crate) struct Shown {
    text: String,
    blocks: Vec<Block>,
    look: Option<Look>,
    /// The blocks' heights: laid out, or guessed.
    heights: Vec<f32>,
    known: Vec<bool>,
    /// Every block before this one is known.
    next: usize,
    /// The blocks in sight, laid out.
    laid: std::collections::HashMap<usize, Laid>,
    /// A letter laid out when they were. egui keeps it from frame to frame until it empties
    /// its sheet of letters (nearly full, or fonts added): what was laid out before then
    /// points at other letters on the new sheet.
    sheet: Option<Arc<egui::Galley>>,
}

/// What showing a note's words came to.
pub(crate) struct Painted {
    pub spot: Option<Spot>,
    /// How much the words over the view turned out higher than was guessed: the view moves
    /// with them, or what is read would jump.
    pub shift: f32,
}

/// What is left free around the words, as in the box they are typed in.
const MARGIN: Vec2 = egui::vec2(4.0, 2.0);

impl Shown {
    /// `text` read (kept from the last frame when it is the same).
    pub fn set(&mut self, text: &str) {
        if self.text == text && !self.blocks.is_empty() {
            return;
        }
        self.text = text.to_string();
        self.blocks = read(text);
        self.look = None;
        self.laid.clear();
    }

    /// Nothing of it would be seen (marks alone): it is shown as it is typed.
    pub fn is_blank(&self) -> bool {
        self.blocks.iter().all(|b| match &b.kind {
            Kind::Rule | Kind::Row { .. } => false,
            Kind::Code { .. } => self.text[b.src.clone()].trim().is_empty(),
            Kind::Item { .. } => false,
            Kind::Text(_) | Kind::Head(..) => b
                .spans()
                .all(|s| self.text[s.src.clone()].trim().is_empty()),
        })
    }

    /// How many blocks are kept laid out.
    #[cfg(test)]
    pub fn laid_out(&self) -> usize {
        self.laid.len()
    }

    /// The words without their marks, for a screen reader.
    pub fn plain(&self) -> String {
        plain_of(&self.text, &self.blocks)
    }

    /// Makes room in `heights` for how the note looks now.
    fn fit(&mut self, layer: &Layer<'_>) {
        let look = layer.look;
        let sheet = layer.ui.painter().layout_no_wrap(
            "0".to_string(),
            egui::FontId::proportional(12.0),
            egui::Color32::WHITE,
        );
        let same = |old: &Arc<egui::Galley>| Arc::ptr_eq(old, &sheet);
        if !self.sheet.as_ref().is_some_and(same) {
            self.sheet = Some(sheet);
            self.laid.clear();
        }
        if self.look.as_ref() == Some(look) {
            return;
        }
        let zoomed = self.look.as_ref().and_then(|old| {
            let (px, wide) = (look.px() / old.px(), look.width / old.width);
            (self.heights.len() == self.blocks.len() && (wide / px - 1.0).abs() < 0.05)
                .then_some(px)
        });
        match zoomed {
            // The same lines, larger or smaller.
            Some(by) => self.heights.iter_mut().for_each(|h| *h *= by),
            None => self.heights = self.blocks.iter().map(|b| layer.guess(b)).collect(),
        }
        self.known = vec![false; self.blocks.len()];
        self.next = 0;
        self.look = Some(look.clone());
        self.laid.clear();
    }

    /// Draws what of the words is in `view` (in the content's own coordinates, as a scroll
    /// area gives it) and makes the content as high as all of them. `pointer`: where it is,
    /// when it is over them.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: Rect,
        look: &Look,
        pointer: Option<Pos2>,
    ) -> Painted {
        let text = std::mem::take(&mut self.text);
        let origin = ui.max_rect().min + MARGIN;
        let mut out = Painted {
            spot: None,
            shift: 0.0,
        };
        {
            let layer = Layer {
                ui,
                text: &text,
                look,
            };
            self.fit(&layer);
            let (from, to) = (view.min.y - MARGIN.y, view.max.y - MARGIN.y);
            let mut y = 0.0_f32;
            let mut seen = 0..0;
            let mut last = None;
            for i in 0..self.blocks.len() {
                if y > to {
                    break;
                }
                if y + self.heights[i] >= from {
                    if !self.laid.contains_key(&i) {
                        let laid = layer.block(&self.blocks[i], i == 0);
                        self.heights[i] = laid.height;
                        self.known[i] = true;
                        self.laid.insert(i, laid);
                    }
                    if seen.is_empty() {
                        seen = i..i;
                    }
                    seen.end = i + 1;
                    let at = egui::pos2(origin.x, origin.y + y);
                    paint(ui, &self.laid[&i], at, look);
                    if let Some(p) = pointer
                        && (p.y >= at.y || last.is_none())
                    {
                        last = Some((i, p - at));
                    }
                }
                y += self.heights[i];
            }
            self.laid.retain(|i, _| seen.contains(i));
            out.spot = last.and_then(|(i, p)| {
                spot_in(&text, &self.blocks[i], self.laid.get(&i)?, p.to_pos2())
            });
            // The rest are measured a little at a time, for the length of the scroll bar.
            let start = std::time::Instant::now();
            while self.next < self.blocks.len() {
                let i = self.next;
                if !self.known[i] {
                    let high = layer.block(&self.blocks[i], i == 0).height;
                    if i < seen.start {
                        out.shift += high - self.heights[i];
                    }
                    self.heights[i] = high;
                    self.known[i] = true;
                }
                self.next += 1;
                if start.elapsed().as_millis() >= 4 {
                    ui.ctx().request_repaint();
                    break;
                }
            }
        }
        self.text = text;
        let high: f64 = self.heights.iter().map(|h| f64::from(*h)).sum();
        ui.set_width(ui.available_width());
        ui.set_height(high as f32 + MARGIN.y * 2.0);
        out
    }
}

fn paint(ui: &egui::Ui, laid: &Laid, at: Pos2, look: &Look) {
    let p = ui.painter();
    let by = at.to_vec2();
    let thin = egui::Stroke::new((look.px() / 14.0).max(1.0), look.ink(0.45));
    for s in &laid.shapes {
        match s {
            Shape::Shade(r) => {
                p.rect_filled(r.translate(by), 0.0, look.ink(0.10));
            }
            Shape::Bar(r) => {
                p.rect_filled(r.translate(by), 1.0, look.ink(0.45));
            }
            Shape::Line(a, b) => {
                p.line_segment([*a + by, *b + by], thin);
            }
            Shape::Dot(c, r, depth) => {
                let c = *c + by;
                match depth % 3 {
                    0 => p.circle_filled(c, *r, look.format.color),
                    1 => p.circle_stroke(c, *r, egui::Stroke::new(r * 0.5, look.format.color)),
                    _ => p.rect_filled(
                        Rect::from_center_size(c, Vec2::splat(r * 1.8)),
                        0.0,
                        look.format.color,
                    ),
                };
            }
            Shape::Box { rect, done, .. } => {
                let r = rect.translate(by);
                let line = egui::Stroke::new((r.width() / 11.0).max(1.0), look.ink(0.8));
                p.rect_stroke(r, r.width() * 0.15, line, egui::StrokeKind::Inside);
                if *done {
                    let on = |x: f32, y: f32| r.min + r.size() * egui::vec2(x, y);
                    let line = egui::Stroke::new((r.width() / 7.0).max(1.2), look.format.color);
                    p.line_segment([on(0.22, 0.52), on(0.43, 0.74)], line);
                    p.line_segment([on(0.43, 0.74), on(0.80, 0.27)], line);
                }
            }
        }
    }
    for piece in &laid.pieces {
        let pos = at + piece.at;
        p.galley(pos, piece.galley.clone(), look.format.color);
        if let Some(bold) = &piece.bold {
            crate::memofont::paint_bold(p, pos, bold.clone(), piece.px);
        }
    }
}

/// The letter of `galley` that `p` is on.
fn letter_at(galley: &egui::Galley, p: Pos2) -> Option<usize> {
    let mut before = 0;
    for row in &galley.rows {
        let r = row.rect();
        if (r.min.y..=r.max.y).contains(&p.y) {
            let x = p.x - row.pos.x;
            let i = row
                .glyphs
                .iter()
                .position(|g| (g.pos.x..=g.max_x()).contains(&x));
            return i.map(|i| before + i);
        }
        before += row.char_count_including_newline().0;
    }
    None
}

/// What is at `p` of a block.
fn spot_in(text: &str, b: &Block, laid: &Laid, p: Pos2) -> Option<Spot> {
    let check = laid.shapes.iter().find_map(|s| match s {
        Shape::Box { rect, at, .. } if rect.expand(rect.width() * 0.25).contains(p) => Some(*at),
        _ => None,
    });
    // The words nearest to it: of a table's row, the cell it is in.
    let away = |piece: &Piece| {
        let r = piece.galley.rect.translate(piece.at);
        (r.min.x - p.x).max(p.x - r.max.x).max(0.0)
    };
    let near = laid
        .pieces
        .iter()
        .filter(|piece| !piece.from.is_empty())
        .min_by(|a, b| away(a).total_cmp(&away(b)));
    let Some(piece) = near else {
        return Some(Spot {
            at: b.src.end,
            link: None,
            check,
        });
    };
    let on = p - piece.at;
    let from_of = |letter: usize| {
        let i = piece.from.partition_point(|f| f.letter <= letter);
        &piece.from[i.max(1) - 1]
    };
    let link = letter_at(&piece.galley, on).and_then(|l| from_of(l).link.clone());
    let letter = piece.galley.cursor_from_pos(on.to_vec2()).index.0;
    let all = piece.galley.text().chars().count();
    let at = if letter >= all && !matches!(b.kind, Kind::Row { .. }) {
        // After its last letter: after the marks that end it too.
        b.src.end
    } else {
        let f = from_of(letter);
        let words = &text[f.src.clone()];
        let into = letter - f.letter;
        match words.char_indices().nth(into) {
            _ if f.brk => f.src.start,
            Some((byte, _)) => f.src.start + byte,
            None => f.src.end,
        }
    };
    Some(Spot { at, link, check })
}

fn plain_of(text: &str, blocks: &[Block]) -> String {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match &b.kind {
            Kind::Code { .. } => out.push_str(&text[b.src.clone()]),
            Kind::Row { cells, .. } => {
                for (c, spans) in cells.iter().enumerate() {
                    if c > 0 {
                        out.push('\t');
                    }
                    words_into(text, spans, &mut out);
                }
            }
            Kind::Item { mark, spans, .. } => {
                match mark {
                    Mark::Dot => out.push_str("• "),
                    Mark::Number(src) => {
                        out.push_str(&text[src.clone()]);
                        out.push(' ');
                    }
                    Mark::Check { done, .. } => out.push_str(if *done { "☑ " } else { "☐ " }),
                }
                words_into(text, spans, &mut out);
            }
            Kind::Text(spans) | Kind::Head(_, spans) => words_into(text, spans, &mut out),
            Kind::Rule => {}
        }
    }
    out
}

fn words_into(text: &str, spans: &[Span], out: &mut String) {
    for s in spans {
        out.push_str(if s.brk { " " } else { &text[s.src.clone()] });
    }
}

/// The first line of `text` that has words, without its marks: what a note zoomed far out
/// shows.
pub(crate) fn first_line(text: &str) -> String {
    let near = text
        .char_indices()
        .nth(400)
        .map_or(text, |(i, _)| &text[..i]);
    let blocks = read(near);
    let plain = plain_of(near, &blocks);
    let line = plain.lines().find(|l| !l.trim().is_empty());
    line.unwrap_or("").to_string()
}

/// The text with the box at byte `at` ticked, or not any more.
pub(crate) fn tick(text: &mut String, at: usize) {
    let to = match text.as_bytes().get(at) {
        Some(b' ') => "x",
        Some(b'x' | b'X') => " ",
        _ => return,
    };
    text.replace_range(at..at + 1, to);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a line's letters are, each run with its marks: *b*old, *i*talic, *s*truck, *c*ode.
    fn runs(text: &str) -> Vec<(String, String)> {
        Inline::read(text, 0..text.len())
            .iter()
            .map(|s| {
                let mut how = String::new();
                for (on, c) in [
                    (s.how.bold, 'b'),
                    (s.how.italic, 'i'),
                    (s.how.strike, 's'),
                    (s.how.code, 'c'),
                ] {
                    if on {
                        how.push(c);
                    }
                }
                if let Some(l) = &s.link {
                    how = format!("{how}>{l}");
                }
                let words = if s.brk { "\n" } else { &text[s.src.clone()] };
                (words.to_string(), how)
            })
            .collect()
    }

    fn run(words: &str, how: &str) -> (String, String) {
        (words.to_string(), how.to_string())
    }

    #[test]
    fn emphasis_is_read_with_hangul_against_its_marks() {
        assert_eq!(
            runs("이것은 **\"강조\"**는 *기울임*과 ~~취소~~"),
            [
                run("이것은 ", ""),
                run("\"강조\"", "b"),
                run("는 ", ""),
                run("기울임", "i"),
                run("과 ", ""),
                run("취소", "s"),
            ]
        );
        assert_eq!(runs("***둘 다***"), [run("둘 다", "bi")]);
        assert_eq!(
            runs("**굵게 *안쪽***"),
            [run("굵게 ", "b"), run("안쪽", "bi")]
        );
        assert_eq!(runs("*밖 **안***"), [run("밖 ", "i"), run("안", "bi")]);
        assert_eq!(
            runs("__굵게__ _기울임_"),
            [run("굵게", "b"), run(" ", ""), run("기울임", "i")]
        );
    }

    /// Words that only look like marks stay as they were typed.
    #[test]
    fn what_is_not_markdown_is_left_alone() {
        for plain in [
            "2*3*4 = 24",
            "2**3**4",
            "my_var_name 과 __init__.py 아님 a__b__c",
            "a * b * c",
            "**끝이 없음",
            "~대략~ 3~5개",
            "[서울](본사)",
            "[1] 각주",
            "`끝이 없음",
            "<b>태그</b>",
            "a < b > c",
            "****",
            "C:\\Users\\me",
            "a*b* c",
            "snake_case_ 이름",
        ] {
            let shown: String = runs(plain).into_iter().map(|r| r.0).collect();
            let marked = runs(plain).iter().any(|r| !r.1.is_empty());
            // `__init__` alone is bold in Markdown; here it is followed by ".py".
            if plain.contains("__init__") {
                assert!(shown.contains("my_var_name") && shown.contains("a__b__c"));
                continue;
            }
            assert_eq!(shown, plain);
            assert!(!marked, "{plain}: {:?}", runs(plain));
        }
    }

    /// 12-31: the backslashes of a Windows path are letters of it.
    #[test]
    fn a_path_keeps_its_backslashes() {
        let said = |text: &str| -> String { runs(text).into_iter().map(|(w, _)| w).collect() };
        for path in [
            r"\\server\share",
            r"폴더: \\nas-01\공유\[2026] 자료",
            r"C:\[2026-09]\_임시\a.txt",
            r"(\\server\share$\x)",
            r"D:\\x",
        ] {
            assert_eq!(said(path), path);
        }
        assert_eq!(runs(r"**\\server\share**"), [run(r"\\server\share", "b")]);
        // Marks elsewhere are what they were.
        assert_eq!(said(r"\*별\* \\ 1\. a\_b"), r"*별* \ 1. a_b");
        assert_eq!(said(r"\\*x"), r"\*x");
        assert_eq!(said(&r"\\".repeat(5_000)), r"\".repeat(5_000));
    }

    #[test]
    fn code_escapes_and_breaks() {
        assert_eq!(
            runs("`a*b*` 와 ``x`y`` \\*별\\* 줄<br>바꿈"),
            [
                run("a*b*", "c"),
                run(" 와 ", ""),
                run("x`y", "c"),
                run(" ", ""),
                run("*별", ""),
                run("* 줄", ""),
                run("\n", ""),
                run("바꿈", ""),
            ]
        );
        // A mark inside code does not end what began before it.
        assert_eq!(
            runs("**굵게 `**` 끝**"),
            [run("굵게 ", "b"), run("**", "bc"), run(" 끝", "b")]
        );
    }

    #[test]
    fn links_open_only_what_a_browser_or_mail_does() {
        assert_eq!(
            runs("[**문서**](https://a.com/x_(1) \"제목\") 참고"),
            [run("문서", "b>https://a.com/x_(1)"), run(" 참고", "")]
        );
        assert_eq!(
            runs("https://naver.com에서, (https://a.com/b)."),
            [
                run("https://naver.com", ">https://naver.com"),
                run("에서, (", ""),
                run("https://a.com/b", ">https://a.com/b"),
                run(").", ""),
            ]
        );
        assert_eq!(
            runs("https://ko.wikipedia.org/wiki/한국 보기"),
            [
                run(
                    "https://ko.wikipedia.org/wiki/한국",
                    ">https://ko.wikipedia.org/wiki/한국"
                ),
                run(" 보기", "")
            ]
        );
        assert_eq!(
            runs("<https://a.com>"),
            [run("https://a.com", ">https://a.com")]
        );
        assert_eq!(runs("[메일](mailto:a@b.c)"), [run("메일", ">mailto:a@b.c")]);
        assert_eq!(
            runs("![그림](www.a.com/1.png)"),
            [run("그림", ">https://www.a.com/1.png")]
        );
        for not in [
            "[x](javascript:alert(1))",
            "[x](file:///C:/a.exe)",
            "[x](C:\\a.exe)",
            "<file:///a>",
        ] {
            assert!(runs(not).iter().all(|r| !r.1.contains('>')), "{not}");
        }
    }

    /// The kinds of a text's lines, in short.
    fn kinds(text: &str) -> Vec<String> {
        read(text)
            .iter()
            .map(|b| {
                let words = |s: &[Span]| {
                    let mut out = String::new();
                    words_into(text, s, &mut out);
                    out
                };
                let kind = match &b.kind {
                    Kind::Text(s) => format!("t:{}", words(s)),
                    Kind::Head(n, s) => format!("h{n}:{}", words(s)),
                    Kind::Item { depth, mark, spans } => {
                        let mark = match mark {
                            Mark::Dot => "-".to_string(),
                            Mark::Number(r) => text[r.clone()].to_string(),
                            Mark::Check { done, .. } => format!("[{done}]"),
                        };
                        format!("{depth}{mark}{}", words(spans))
                    }
                    Kind::Rule => "rule".into(),
                    Kind::Code { .. } => format!("c:{}", &text[b.src.clone()]),
                    Kind::Row { cells, .. } => {
                        let cells: Vec<String> = cells.iter().map(|c| words(c)).collect();
                        format!("r:{}", cells.join("|"))
                    }
                };
                format!("{}{kind}", ">".repeat(b.quote))
            })
            .collect()
    }

    #[test]
    fn a_line_is_what_its_start_says() {
        let text = "# 제목 #\n\n본문\n- 하나\n  - 둘\n    1. 셋\n- 넷\n3) 다섯\n* [ ] 할 일\n- [x] 한 일\n> 인용 **글**\n> - 목록\n---\n```rust\nfn a() {}\n\n```\n#태그\n>_<\n-5도\n   들여쓴 글";
        assert_eq!(
            kinds(text),
            [
                "h1:제목",
                "t:",
                "t:본문",
                "0-하나",
                "1-둘",
                "21.셋",
                "0-넷",
                "03)다섯",
                "0[false]할 일",
                "0[true]한 일",
                ">t:인용 글",
                ">0-목록",
                "rule",
                "c:fn a() {}",
                "c:",
                "t:#태그",
                "t:>_<",
                "t:-5도",
                "t:   들여쓴 글",
            ]
        );
    }

    /// Code in a list is as far in as the marks around it, which is not part of the code.
    #[test]
    fn code_in_a_list_loses_the_lists_indent_only() {
        assert_eq!(
            kinds("- 목록\n  ```\n  if a {\n    b\n c\n  ```\n끝"),
            ["0-목록", "c:if a {", "c:  b", "c:c", "t:끝"]
        );
    }

    /// Far down a long text the lines above are measured little by little, and what is read
    /// stays where it is while they turn out higher or lower than was guessed.
    #[test]
    fn what_is_read_stays_while_the_lines_above_are_measured() {
        let text = "WWWW iiii llll, **굵은 글자**가 섞여 있어서 어림한 높이와 다른 줄입니다. `code`\n### 제목 하나\n"
            .repeat(3_000);
        let ctx = egui::Context::default();
        let look = Look {
            format: TextFormat::simple(egui::FontId::proportional(14.0), Color32::WHITE),
            bold: false,
            link: Color32::WHITE,
            width: 150.0,
            align: TextAlign::Left,
            lines: Vec::new(),
        };
        let mut shown = Shown::default();
        shown.set(&text);
        let mut top = 60_000.0_f32;
        let mut first = None;
        let mut moved = 0.0;
        for _ in 0..20_000 {
            let raw = egui::RawInput::default();
            let _ = crate::theme::test_pass(&ctx, raw, |ctx| {
                egui::Area::new(egui::Id::unique("t")).show(ctx, |ui| {
                    ui.set_width(200.0);
                    let view = Rect::from_min_size(egui::pos2(0.0, top), egui::vec2(200.0, 300.0));
                    let shift = shown.show(ui, view, &look, None).shift;
                    top += shift;
                    moved += shift.abs();
                });
            });
            let (line, place) = *first.get_or_insert_with(|| {
                let line = *shown.laid.keys().max().unwrap();
                (line, f32::NAN)
            });
            let above: f64 = shown.heights[..line].iter().map(|h| f64::from(*h)).sum();
            let at = above as f32 - top;
            if place.is_nan() {
                first = Some((line, at));
                continue;
            }
            assert!(shown.laid.contains_key(&line), "it went out of sight");
            assert!((at - place).abs() < 2.0, "it moved from {place} to {at}");
            if shown.next == shown.blocks.len() {
                break;
            }
        }
        assert_eq!(shown.next, shown.blocks.len(), "all are measured");
        assert!(moved > 100.0, "the guess was off by only {moved}");
    }

    /// A line keeps its number in the text (its side goes by it), whatever is not shown.
    #[test]
    fn lines_keep_their_numbers() {
        let text = "a\n```\nb\n```\nc\r\n| x | y |\n|---|:-:|\n| 1 | 2 |\nd";
        let lines: Vec<usize> = read(text).iter().map(|b| b.line).collect();
        assert_eq!(lines, [0, 2, 4, 5, 7, 8]);
        assert_eq!(kinds(text)[2], "t:c", "no carriage return in it");
    }

    #[test]
    fn a_table_keeps_every_cell() {
        let text = "| 이름 | 값 |\n|:--|--:|\n| a\\|b | `c|d` |\n| 1 | 2 | 3 |\n| 하나 |\n끝";
        assert_eq!(
            kinds(text),
            ["r:이름|값", "r:a|b|c|d", "r:1|2|3", "r:하나", "t:끝"]
        );
        let Kind::Row { table, .. } = &read(text)[0].kind else {
            panic!("a row");
        };
        assert_eq!(table.sides, [Side::Left, Side::Right, Side::Left]);
        // No line under it that says so: just words with a bar.
        assert_eq!(kinds("a | b\nc | d"), ["t:a | b", "t:c | d"]);
    }

    /// Code with no end runs to the last line, and a text nothing of would be seen is known,
    /// to be shown as it is typed.
    #[test]
    fn unfinished_code_and_marks_alone() {
        assert_eq!(kinds("```\na\n# b"), ["c:a", "c:# b"]);
        let mut s = Shown::default();
        for (text, blank) in [
            ("```\n```", true),
            ("# ", true),
            (" \n\n", true),
            ("**\n", false),
            ("---", false),
            ("- 하나", false),
        ] {
            s.set(text);
            assert_eq!(s.is_blank(), blank, "{text:?}");
        }
    }

    #[test]
    fn columns_share_the_room() {
        assert_eq!(shared_out(&[10.0, 20.0], 100.0), [10.0, 20.0]);
        assert_eq!(shared_out(&[10.0, 200.0, 100.0], 90.0), [10.0, 40.0, 40.0]);
        let many = shared_out(&vec![50.0; 100], 100.0);
        assert!((many.iter().sum::<f32>() - 100.0).abs() < 0.01);
    }

    #[test]
    fn a_box_is_ticked_and_unticked() {
        let mut text = "- [ ] 우유".to_string();
        let Kind::Item {
            mark: Mark::Check { at, .. },
            ..
        } = read(&text)[0].kind
        else {
            panic!("a box");
        };
        tick(&mut text, at);
        assert_eq!(text, "- [x] 우유");
        tick(&mut text, at);
        assert_eq!(text, "- [ ] 우유");
        tick(&mut text, 0);
        assert_eq!(text, "- [ ] 우유", "no box there");
    }

    #[test]
    fn far_out_a_note_shows_its_first_words() {
        assert_eq!(first_line("\n\n## **회의** 메모\n본문"), "회의 메모");
        assert_eq!(first_line("---\n- 하나"), "• 하나");
        assert_eq!(first_line(""), "");
    }

    /// However a long line is made up, reading it takes time by its length.
    #[test]
    fn long_lines_are_read_quickly() {
        let n = 60_000;
        for unit in [
            "*a ", "**a ", "_a ", "`a ", "``` ", "[a ", "[a](", "<a ", "~~a ", "***a", "> ", "\\*",
            "http://",
        ] {
            let text = unit.repeat(n);
            let start = std::time::Instant::now();
            let blocks = read(&text);
            let took = start.elapsed();
            assert!(!blocks.is_empty());
            assert!(took.as_secs_f32() < 5.0, "{unit:?}: {took:?}");
        }
    }

    /// Whatever is typed, every span is inside its line and on letters' edges, and all the
    /// words shown are in the text.
    #[test]
    fn any_text_is_read_whole() {
        let bits = [
            "*",
            "**",
            "_",
            "`",
            "```",
            "\n",
            " ",
            "- ",
            "1. ",
            "[",
            "](",
            ")",
            "https://a.b",
            "|",
            "|-|",
            "> ",
            "#",
            "가",
            "나다",
            "a",
            "\\",
            "~~",
            "<br>",
            "<",
            ">",
            "\r\n",
            "[x] ",
            "\t",
            "😀",
            "---",
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..20_000 {
            let text: String = (0..next(24)).map(|_| bits[next(bits.len())]).collect();
            let mut line = 0;
            for (i, b) in read(&text).iter().enumerate() {
                assert!(i == 0 || b.line > line, "{text:?}");
                line = b.line;
                assert!(text.get(b.src.clone()).is_some(), "{text:?}");
                let mut at = b.src.start;
                for s in b.spans() {
                    assert!(
                        s.src.start >= at && s.src.end <= b.src.end,
                        "{text:?}: {s:?}"
                    );
                    assert!(text.get(s.src.clone()).is_some(), "{text:?}: {s:?}");
                    at = s.src.end;
                }
            }
        }
    }
}
