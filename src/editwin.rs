//! The window an answer is corrected in before it goes on. The text, with buttons that put
//! Markdown marks on it, beside the page it makes; one of its tables in a grid like a
//! spreadsheet's; the file a save node wrote, read back after it was changed in Excel or
//! Word; and a correction asked of the AI. Applied, the AI's answer is kept as the previous
//! output and the corrected text goes on to the nodes after it, which "run the nodes after"
//! makes again without running it.
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, LazyLock};

use eframe::egui;

use crate::filegen::Block;
use crate::gui::OwnUndo as _;
use crate::i18n::{Lang, t};
use crate::node::CellAlign;
use crate::run::JobResult;
use crate::state::App;
use crate::theme::{palette, subtle, theme_button};

/// Rows and columns a grid grows to by pasting or adding.
const MAX_ROWS: usize = 20_000;
const MAX_COLS: usize = 256;
/// Changes of a grid "undo" takes back, and the cells they may hold together (each step
/// that moves rows keeps the whole table: 200 of a big one took gigabytes).
const UNDO_STEPS: usize = 200;
const UNDO_CELLS: usize = 4_000_000;
/// The row-number column's width.
const ROW_HEAD_W: f32 = 40.0;

/// What is being corrected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A node's output.
    Output(usize),
    /// The draft an approval node waits with.
    Draft(usize),
}

impl Target {
    pub(crate) fn node(self) -> usize {
        match self {
            Target::Output(id) | Target::Draft(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Text,
    Table,
}

pub(crate) struct EditWin {
    pub(crate) target: Target,
    pub(crate) tab: Tab,
    pub(crate) text: String,
    /// The text as it was when the window opened.
    pub(crate) original: String,
    /// The file it was read back from and what changed in it.
    pub(crate) read_back: Option<String>,
    /// The table being edited (on the table tab only).
    pub(crate) grid: Option<Grid>,
    /// The text's tables, rows by columns, for the list to pick one from.
    tables: Vec<(usize, usize)>,
    table_index: usize,
    /// What the AI is asked to change.
    pub(crate) ask: String,
    pub(crate) note: String,
    ai: Option<AiFix>,
    /// The AI's corrected text that came after the text was changed by hand: asked about,
    /// not put in over the changes.
    pub(crate) offer: Option<String>,
    /// What it corrects was replaced (the node ran again) while it was open: asked before
    /// the new answer is written over.
    pub(crate) stale: bool,
    /// The texts before the format buttons and the AI changed it, for "undo".
    before: Vec<String>,
    /// The text box's selection (characters) as it last had it.
    sel: Range<usize>,
    parsed: Option<(u64, crate::reportview::Parsed)>,
    /// Asking whether to throw the changes away.
    pub(crate) discard: bool,
    pub(crate) raise: bool,
    /// Not drawn yet: the text box still has the undo of the window before.
    fresh: bool,
}

/// A correction asked of the AI. Dropped (cancelled, the window closed), it stops reading
/// the answer.
struct AiFix {
    rx: mpsc::Receiver<JobResult>,
    /// The text it was given.
    sent: String,
    stop: Arc<AtomicBool>,
}

impl Drop for AiFix {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl EditWin {
    pub(crate) fn new(target: Target, text: String) -> Self {
        let len = text.chars().count();
        Self {
            target,
            tab: Tab::Text,
            original: text.clone(),
            text,
            read_back: None,
            grid: None,
            tables: Vec::new(),
            table_index: 0,
            ask: String::new(),
            note: String::new(),
            ai: None,
            offer: None,
            stale: false,
            before: Vec::new(),
            sel: len..len,
            parsed: None,
            discard: false,
            raise: false,
            fresh: true,
        }
    }

    pub(crate) fn changed(&self) -> bool {
        self.grid.as_ref().is_some_and(|g| g.dirty) || self.text != self.original
    }

    /// Puts the grid's table back where it was in the text.
    pub(crate) fn sync(&mut self) {
        if let Some(g) = self.grid.as_mut().filter(|g| g.dirty) {
            self.text = g.put(&self.text);
            g.dirty = false;
        }
    }

    /// Opens table `index` of the text in the grid (the last one if there are fewer).
    pub(crate) fn pick_table(&mut self, index: usize) {
        self.sync();
        let found = tables_in(&self.text);
        self.tables = found.iter().map(|g| (g.rows.len(), g.cols())).collect();
        self.table_index = index.min(found.len().saturating_sub(1));
        self.grid = found.into_iter().nth(self.table_index);
    }

    /// Opens the table that starts on or after `line`.
    fn pick_table_at(&mut self, line: usize) {
        let at = tables_in(&self.text)
            .iter()
            .position(|g| match &g.source {
                Source::Markdown(l) | Source::DelimitedPart(_, l) => l.end > line,
                _ => false,
            })
            .unwrap_or(0);
        self.pick_table(at);
    }

    pub(crate) fn show_tab(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        match tab {
            Tab::Text => {
                self.sync();
                self.grid = None;
            }
            Tab::Table => self.pick_table(self.table_index),
        }
        self.tab = tab;
    }

    /// Replaces the text as one step "undo" takes back.
    pub(crate) fn replace_text(&mut self, text: String) {
        self.sync();
        self.before.push(std::mem::replace(&mut self.text, text));
        if self.tab == Tab::Table {
            self.pick_table(self.table_index);
        }
    }

    /// Puts the AI's corrected text in, or keeps it aside when the text was changed while
    /// it was on its way.
    fn take_fix(&mut self, text: String, typed: bool, lang: Lang) {
        let text = unfenced(&text, &self.text);
        if typed {
            self.offer = Some(text);
            self.note = t(
                lang,
                "AI가 고친 글이 왔지만, 그동안 글을 더 고쳐서 바로 넣지 않았습니다.",
            )
            .to_string();
            return;
        }
        self.replace_text(text);
        self.note = t(
            lang,
            "AI가 고친 글을 넣었습니다. 마음에 들지 않으면 '되돌리기'를 누르세요.",
        )
        .to_string();
    }

    pub(crate) fn undo_text(&mut self) -> bool {
        let Some(text) = self.before.pop() else {
            return false;
        };
        self.text = text;
        if self.tab == Tab::Table {
            self.grid = None;
            self.pick_table(self.table_index);
        }
        true
    }

    /// Puts `mark` on the selection, as the button does.
    pub(crate) fn mark(&mut self, mark: Mark, lang: Lang) {
        let (text, sel) = put_mark(&self.text, self.sel.clone(), mark, lang);
        self.before.push(std::mem::replace(&mut self.text, text));
        self.sel = sel.clone();
        if mark == Mark::Table {
            let line = line_of(&self.text, sel.start);
            self.tab = Tab::Table;
            self.pick_table_at(line);
        }
    }
}

/// Where a grid's table came from, and so how it goes back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    /// A Markdown table on these lines of the text.
    Markdown(Range<usize>),
    /// The whole text, its values split by this character (CSV, TSV).
    Delimited(char),
    /// One of several such tables, parted by blank rows: on these lines of the text.
    DelimitedPart(char, Range<usize>),
    /// The whole text, a JSON array of objects (in a code fence or not); what each column
    /// and each cell held (by place, not by name: a renamed column's numbers went back as
    /// words), so a number goes back as a number and a missing field stays missing.
    Json { fenced: bool, kinds: Kinds },
}

/// What a JSON table's columns and cells held; the cells row by row as the grid's, the
/// header's row too.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Kinds {
    cols: Vec<Kind>,
    cells: Vec<Vec<Kind>>,
}

/// What a JSON column or cell held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Bool,
    /// Arrays or objects, kept as JSON.
    Raw,
    /// A cell only: `null`.
    Null,
    /// A cell only: its object did not have the field.
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
enum Undo {
    /// A cell's words before they were typed over.
    Cell(usize, usize, String),
    Whole(Vec<Vec<String>>, Vec<CellAlign>, bool, Option<Kinds>),
}

impl Undo {
    /// The cells it holds, for the room the steps take together.
    fn cells(&self) -> usize {
        match self {
            Undo::Cell(..) => 1,
            Undo::Whole(rows, ..) => rows.len() * rows.first().map_or(1, Vec::len),
        }
    }
}

/// The order a grid's rows are shown in, and what it was worked out for.
#[derive(Clone, Debug, PartialEq)]
struct View {
    sort: Option<(usize, bool)>,
    header: bool,
    order: Arc<Vec<usize>>,
}

/// One table of the text, every row as wide as the widest.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    pub(crate) rows: Vec<Vec<String>>,
    pub(crate) aligns: Vec<CellAlign>,
    /// The first row names the columns.
    pub(crate) header: bool,
    pub(crate) source: Source,
    /// Rows shown by a column (column, largest first); the table keeps its order until
    /// "keep this order".
    pub(crate) sort: Option<(usize, bool)>,
    /// Changed since it was last put back in the text.
    pub(crate) dirty: bool,
    undo: Vec<Undo>,
    /// The cell typed in and its words when typing began.
    typing: Option<(usize, usize, String)>,
    focused: Option<(usize, usize)>,
    /// The cell to type in next (Enter and the up and down arrows).
    go_to: Option<(usize, usize)>,
    shown: Range<usize>,
    /// The shown order, kept while the rows stay the same rows. Worked out again every
    /// frame it took 68 ms at 20,000 rows, and a number typed in the sorted column moved
    /// its row away at each key.
    view: Option<View>,
}

impl Grid {
    pub(crate) fn new(
        mut rows: Vec<Vec<String>>,
        mut aligns: Vec<CellAlign>,
        source: Source,
    ) -> Self {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        if rows.is_empty() {
            rows.push(Vec::new());
        }
        for row in &mut rows {
            row.resize(cols, String::new());
        }
        aligns.resize(cols, CellAlign::Auto);
        Self {
            rows,
            aligns,
            header: true,
            source,
            sort: None,
            dirty: false,
            undo: Vec::new(),
            typing: None,
            focused: None,
            go_to: None,
            shown: 0..0,
            view: None,
        }
    }

    pub(crate) fn cols(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    fn is_json(&self) -> bool {
        matches!(self.source, Source::Json { .. })
    }

    fn kinds(&mut self) -> Option<&mut Kinds> {
        match &mut self.source {
            Source::Json { kinds, .. } => Some(kinds),
            _ => None,
        }
    }

    /// Ends the typing under way: what its cell held before becomes a step to undo.
    fn settle_typing(&mut self) {
        if let Some((r, c, was)) = self.typing.take()
            && self
                .rows
                .get(r)
                .and_then(|row| row.get(c))
                .is_some_and(|now| *now != was)
        {
            self.undo.push(Undo::Cell(r, c, was));
        }
    }

    fn begin_typing(&mut self, r: usize, c: usize) {
        if self.typing.as_ref().is_none_or(|t| (t.0, t.1) != (r, c)) {
            self.settle_typing();
            self.typing = Some((r, c, self.rows[r][c].clone()));
        }
    }

    fn save(&mut self) {
        self.settle_typing();
        let kinds = self.kinds().cloned();
        self.undo.push(Undo::Whole(
            self.rows.clone(),
            self.aligns.clone(),
            self.header,
            kinds,
        ));
        let mut cells: usize = self.undo.iter().map(Undo::cells).sum();
        while self.undo.len() > UNDO_STEPS || (cells > UNDO_CELLS && self.undo.len() > 1) {
            cells -= self.undo.remove(0).cells();
        }
        self.view = None;
        self.dirty = true;
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn undo(&mut self) -> bool {
        self.settle_typing();
        match self.undo.pop() {
            Some(Undo::Cell(r, c, was)) => {
                if let Some(cell) = self.rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                    *cell = was;
                }
            }
            Some(Undo::Whole(rows, aligns, header, was)) => {
                self.rows = rows;
                self.aligns = aligns;
                self.header = header;
                self.sort = None;
                self.view = None;
                if let (Some(kinds), Some(was)) = (self.kinds(), was) {
                    *kinds = was;
                }
            }
            None => return false,
        }
        self.typing = None;
        self.dirty = true;
        true
    }

    pub(crate) fn insert_row(&mut self, at: usize) {
        if self.rows.len() >= MAX_ROWS {
            return;
        }
        self.save();
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.cols()]);
        if let Some(k) = self.kinds() {
            k.cells.insert(at.min(k.cells.len()), k.cols.clone());
        }
    }

    pub(crate) fn delete_row(&mut self, at: usize) {
        if self.rows.len() <= 1 || at >= self.rows.len() {
            return;
        }
        self.save();
        self.rows.remove(at);
        if let Some(k) = self.kinds().filter(|k| at < k.cells.len()) {
            k.cells.remove(at);
        }
    }

    pub(crate) fn move_row(&mut self, at: usize, up: bool) {
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(to) = to.filter(|to| *to < self.rows.len() && at < self.rows.len()) {
            self.save();
            self.rows.swap(at, to);
            if let Some(k) = self.kinds().filter(|k| at.max(to) < k.cells.len()) {
                k.cells.swap(at, to);
            }
        }
    }

    pub(crate) fn insert_col(&mut self, at: usize) {
        if self.cols() >= MAX_COLS {
            return;
        }
        self.save();
        let at = at.min(self.cols());
        for row in &mut self.rows {
            row.insert(at, String::new());
        }
        if let Some(k) = self.kinds() {
            k.cols.insert(at, Kind::Text);
            k.cells.iter_mut().for_each(|r| r.insert(at, Kind::Text));
        }
        self.aligns.insert(at, CellAlign::Auto);
        self.sort = None;
    }

    pub(crate) fn delete_col(&mut self, at: usize) {
        if self.cols() <= 1 || at >= self.cols() {
            return;
        }
        self.save();
        for row in &mut self.rows {
            row.remove(at);
        }
        if let Some(k) = self.kinds() {
            k.cols.remove(at);
            k.cells.iter_mut().for_each(|r| {
                r.remove(at);
            });
        }
        self.aligns.remove(at);
        self.sort = None;
    }

    pub(crate) fn move_col(&mut self, at: usize, left: bool) {
        let to = if left {
            at.checked_sub(1)
        } else {
            Some(at + 1)
        };
        if let Some(to) = to.filter(|to| *to < self.cols() && at < self.cols()) {
            self.save();
            for row in &mut self.rows {
                row.swap(at, to);
            }
            if let Some(k) = self.kinds() {
                k.cols.swap(at, to);
                k.cells.iter_mut().for_each(|r| r.swap(at, to));
            }
            self.aligns.swap(at, to);
            self.sort = None;
        }
    }

    pub(crate) fn set_align(&mut self, c: usize, align: CellAlign) {
        if c < self.cols() && self.aligns[c] != align {
            self.save();
            self.aligns[c] = align;
        }
    }

    pub(crate) fn set_header(&mut self, header: bool) {
        if header != self.header && !self.is_json() {
            self.save();
            self.header = header;
        }
    }

    /// Text copied from a spreadsheet, put in from cell (`r`, `c`) on, down the rows as
    /// they are shown: rows and columns it runs past are added.
    pub(crate) fn paste(&mut self, r: usize, c: usize, text: &str) {
        let cells = crate::node::parse_tsv(text);
        if cells.is_empty() || r >= self.rows.len() || c >= self.cols() {
            return;
        }
        let order = self.view();
        let from = order.iter().position(|x| *x == r).unwrap_or(r);
        let view = self.view.clone();
        self.save();
        let width = cells.iter().map(Vec::len).max().unwrap_or(0);
        let cols = (c + width).min(MAX_COLS);
        while self.cols() < cols {
            for row in &mut self.rows {
                row.push(String::new());
            }
            if let Some(k) = self.kinds() {
                k.cols.push(Kind::Text);
                k.cells.iter_mut().for_each(|r| r.push(Kind::Text));
            }
            self.aligns.push(CellAlign::Auto);
        }
        let rows = (from + cells.len()).min(MAX_ROWS);
        while self.rows.len() < rows {
            self.rows.push(vec![String::new(); self.cols()]);
            if let Some(k) = self.kinds() {
                k.cells.push(k.cols.clone());
            }
        }
        for (i, line) in cells.iter().enumerate() {
            let at = order.get(from + i).copied().unwrap_or(from + i);
            for (j, cell) in line.iter().enumerate() {
                if let Some(slot) = self.rows.get_mut(at).and_then(|row| row.get_mut(c + j)) {
                    *slot = cell.clone();
                }
            }
        }
        if order.len() == self.rows.len() {
            // The same rows: what was pasted stays where it was put.
            self.view = view;
        }
        self.typing = None;
    }

    /// The table as a spreadsheet takes it from the clipboard: tab-separated, a cell that
    /// holds a tab, a line break or a quote quoted, and none run as a formula.
    pub(crate) fn tsv(&self) -> String {
        self.rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        let cell = crate::filegen::safe_cell(&cell.replace("<br>", "\n"));
                        if cell.contains(['\t', '\n', '"']) {
                            format!("\"{}\"", cell.replace('"', "\"\""))
                        } else {
                            cell
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The order rows are shown in: the header first, the others by the sorted column.
    pub(crate) fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if let Some((c, desc)) = self.sort.filter(|(c, _)| *c < self.cols()) {
            let start = usize::from(self.header).min(order.len());
            order[start..].sort_by(|a, b| {
                let o = compare(&self.rows[*a][c], &self.rows[*b][c]);
                if desc { o.reverse() } else { o }
            });
        }
        order
    }

    /// `order` as it is shown: worked out when the sort is picked or rows come or go, not
    /// when a cell is typed in.
    pub(crate) fn view(&mut self) -> Arc<Vec<usize>> {
        if let Some(v) = &self.view
            && v.sort == self.sort
            && v.header == self.header
            && v.order.len() == self.rows.len()
        {
            return Arc::clone(&v.order);
        }
        let order = Arc::new(self.order());
        self.view = Some(View {
            sort: self.sort,
            header: self.header,
            order: Arc::clone(&order),
        });
        order
    }

    /// Makes the shown order the table's.
    pub(crate) fn keep_order(&mut self) {
        if self.sort.is_none() {
            return;
        }
        let order = self.view();
        self.save();
        self.rows = order.iter().map(|i| self.rows[*i].clone()).collect();
        if let Some(k) = self.kinds() {
            k.cells = order
                .iter()
                .filter_map(|i| k.cells.get(*i).cloned())
                .collect();
        }
        self.sort = None;
    }

    /// `text` with this table put back where it was: its lines replaced (the lines after
    /// it move with it), or the whole text when the table was all of it.
    pub(crate) fn put(&mut self, text: &str) -> String {
        let tail = if text.ends_with('\n') { "\n" } else { "" };
        let out = match &self.source {
            Source::Markdown(lines) => {
                let mut all: Vec<&str> = text.split('\n').collect();
                let start = lines.start.min(all.len());
                let end = lines.end.min(all.len()).max(start);
                let new = markdown_lines(&self.rows, &self.aligns, self.header);
                all.splice(start..end, new.iter().map(String::as_str));
                let out = all.join("\n");
                self.source = Source::Markdown(start..start + new.len());
                return out;
            }
            Source::Delimited(sep) => delimited(&self.rows, *sep),
            Source::DelimitedPart(sep, lines) => {
                let sep = *sep;
                let mut all: Vec<String> = text.split('\n').map(str::to_string).collect();
                let start = lines.start.min(all.len());
                let end = lines.end.min(all.len()).max(start);
                // The line ends of the lines it takes the place of.
                let cr = all.get(start).is_some_and(|l| l.ends_with('\r'));
                let new: Vec<String> = delimited(&self.rows, sep)
                    .split('\n')
                    .map(|l| if cr { format!("{l}\r") } else { l.to_string() })
                    .collect();
                let count = new.len();
                all.splice(start..end, new);
                self.source = Source::DelimitedPart(sep, start..start + count);
                return all.join("\n");
            }
            Source::Json { fenced, kinds } => {
                let body = json_text(&self.rows, kinds);
                if *fenced {
                    format!("```json\n{body}\n```")
                } else {
                    body
                }
            }
        };
        out + tail
    }
}

/// Numbers by their value, before words; words as written.
fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    crate::dataprof::by_value(a, b).unwrap_or_else(|| a.cmp(b))
}

/// A table as Markdown lines: a `|` in a cell written `\|`, a line break `<br>`, and the
/// rule line aligning each column as the grid does. Without a header row, an empty one.
pub(crate) fn markdown_lines(
    rows: &[Vec<String>],
    aligns: &[CellAlign],
    header: bool,
) -> Vec<String> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let line = |cells: &[String]| {
        let cells: Vec<String> = (0..cols)
            .map(|c| {
                cells
                    .get(c)
                    .map(|cell| {
                        cell.replace('|', "\\|")
                            .replace("\r\n", "<br>")
                            .replace('\n', "<br>")
                    })
                    .unwrap_or_default()
            })
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    let blank = vec![String::new(); cols];
    let (head, body) = match rows.split_first() {
        Some((first, rest)) if header => (first.as_slice(), rest),
        _ => (blank.as_slice(), rows),
    };
    let rule: Vec<&str> = (0..cols)
        .map(|c| match aligns.get(c) {
            Some(CellAlign::Left) => ":---",
            Some(CellAlign::Center) => ":---:",
            Some(CellAlign::Right) => "---:",
            _ => "---",
        })
        .collect();
    std::iter::once(line(head))
        .chain(std::iter::once(format!("|{}|", rule.join("|"))))
        .chain(body.iter().map(|row| line(row)))
        .collect()
}

fn delimited(rows: &[Vec<String>], sep: char) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    if cell.contains([sep, '"', '\n', '\r']) {
                        format!("\"{}\"", cell.replace('"', "\"\""))
                    } else {
                        cell.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(&sep.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rows as the JSON array they came from: the first row names the fields, and each
/// value goes back as what it was (a number as a number, an empty cell as the `null` or
/// the missing field it was read from).
fn json_text(rows: &[Vec<String>], kinds: &Kinds) -> String {
    let Some((keys, items)) = rows.split_first() else {
        return "[]".to_string();
    };
    let objects: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let was = kinds.cells.get(i + 1);
            let fields: Vec<String> = keys
                .iter()
                .zip(row)
                .enumerate()
                .filter_map(|(c, (key, value))| {
                    let column = kinds.cols.get(c).copied().unwrap_or(Kind::Text);
                    let cell = was.and_then(|r| r.get(c)).copied().unwrap_or(column);
                    let value = match (cell, value.trim().is_empty()) {
                        (Kind::Missing, true) => return None,
                        (Kind::Null, true) => "null".to_string(),
                        // Filled in by hand: as the rest of its column.
                        (Kind::Missing | Kind::Null, false) => json_value(value, column),
                        _ => json_value(value, cell),
                    };
                    Some(format!("    {}: {value}", json_str(key)))
                })
                .collect();
            if fields.is_empty() {
                "  {}".to_string()
            } else {
                format!("  {{\n{}\n  }}", fields.join(",\n"))
            }
        })
        .collect();
    if objects.is_empty() {
        return "[]".to_string();
    }
    format!("[\n{}\n]", objects.join(",\n"))
}

fn json_value(value: &str, kind: Kind) -> String {
    let v = value.trim();
    match kind {
        Kind::Number | Kind::Bool | Kind::Raw if v.is_empty() => "null".to_string(),
        Kind::Number if serde_json::from_str::<serde_json::Number>(v).is_ok() => v.to_string(),
        Kind::Bool if v == "true" || v == "false" => v.to_string(),
        Kind::Raw if serde_json::from_str::<serde_json::Value>(v).is_ok() => v.to_string(),
        _ => json_str(value),
    }
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

/// A JSON object with its fields in the order written (serde_json's map sorts them), each
/// value as it was written: read as a number, one past 64 bits came back as `1.2e+22`
/// after an edit of another cell (12-22, L14).
struct Ordered(Vec<(String, Box<serde_json::value::RawValue>)>);

/// `raw` (valid JSON) without the space between its parts.
fn compact_json(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let (mut quoted, mut escaped) = (false, false);
    for c in raw.chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if c.is_ascii_whitespace() {
            continue;
        } else {
            quoted = c == '"';
        }
        out.push(c);
    }
    out
}

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some(field) = map.next_entry()? {
                    out.push(field);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(Fields)
    }
}

fn json_grid(text: &str) -> Option<Grid> {
    let trimmed = text.trim();
    let fence = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|rest| rest.strip_suffix("```"));
    let (body, fenced) = match fence {
        Some(inner) => (inner.trim(), true),
        None => (trimmed, false),
    };
    if !body.starts_with('[') {
        return None;
    }
    let items: Vec<Ordered> = serde_json::from_str(body).ok()?;
    if items.is_empty() {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    for item in &items {
        for (key, _) in &item.0 {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    // What each cell holds and its words, item by item.
    let read: Vec<Vec<(Kind, String)>> = items
        .iter()
        .map(|item| {
            keys.iter()
                .map(|key| {
                    let Some((_, raw)) = item.0.iter().find(|(k, _)| k == key) else {
                        return (Kind::Missing, String::new());
                    };
                    let raw = raw.get().trim();
                    match raw.as_bytes().first() {
                        Some(b'n') => (Kind::Null, String::new()),
                        Some(b'"') => (
                            Kind::Text,
                            serde_json::from_str(raw).unwrap_or_else(|_| raw.to_string()),
                        ),
                        Some(b't' | b'f') => (Kind::Bool, raw.to_string()),
                        Some(b'[' | b'{') => (Kind::Raw, compact_json(raw)),
                        _ => (Kind::Number, raw.to_string()),
                    }
                })
                .collect()
        })
        .collect();
    let cols = (0..keys.len())
        .map(|c| {
            let kinds: Vec<Kind> = read
                .iter()
                .map(|row| row[c].0)
                .filter(|k| !matches!(k, Kind::Missing | Kind::Null))
                .collect();
            if kinds.contains(&Kind::Raw) {
                Kind::Raw
            } else if !kinds.is_empty() && kinds.iter().all(|k| *k == Kind::Number) {
                Kind::Number
            } else if !kinds.is_empty() && kinds.iter().all(|k| *k == Kind::Bool) {
                Kind::Bool
            } else {
                Kind::Text
            }
        })
        .collect();
    let cells = std::iter::once(vec![Kind::Text; keys.len()])
        .chain(read.iter().map(|row| row.iter().map(|c| c.0).collect()))
        .collect();
    let kinds = Kinds { cols, cells };
    let mut rows = vec![keys.clone()];
    rows.extend(
        read.into_iter()
            .map(|row| row.into_iter().map(|c| c.1).collect()),
    );
    Some(Grid::new(rows, Vec::new(), Source::Json { fenced, kinds }))
}

/// The whole text as comma- or tab-separated values: two columns at least, on two rows
/// at least, every row as wide.
fn delimited_grid(text: &str) -> Option<Grid> {
    let first = text.lines().find(|l| !l.trim().is_empty())?;
    let sep = if first.contains('\t') {
        '\t'
    } else if first.contains(',') {
        ','
    } else {
        return None;
    };
    // A tab at the end is an empty last cell (12-23, x9).
    let whole = text.trim_matches(|c: char| c.is_whitespace() && c != '\t');
    let mut rows = crate::node::parse_delimited(whole, sep);
    rows.retain(|row| !(row.len() == 1 && row[0].trim().is_empty()));
    let width = rows.first()?.len();
    (width >= 2 && rows.len() >= 2 && rows.iter().all(|row| row.len() == width))
        .then(|| Grid::new(rows, Vec::new(), Source::Delimited(sep)))
}

/// The tables of comma- or tab-separated text: the whole of it, or several parted by blank
/// rows, as the app writes them. Read as one, two tables of one width were joined for good
/// by the first correction, and two of another width had no table to correct (12-24, B3).
fn delimited_grids(text: &str) -> Vec<Grid> {
    let first = text.lines().find(|l| !l.trim().is_empty());
    let sep = match first {
        Some(l) if l.contains('\t') => '\t',
        Some(l) if l.contains(',') => ',',
        _ => return Vec::new(),
    };
    let at = crate::node::parse_delimited_at(text, sep);
    let records: Vec<Vec<String>> = at.iter().map(|(_, row)| row.clone()).collect();
    let tables = crate::dataprof::tables_of(&records);
    let grid = |rows: &Vec<usize>| -> Option<Grid> {
        let wide = rows
            .iter()
            .map(|&r| records[r].iter().rposition(|c| !c.trim().is_empty()))
            .max()??
            + 1;
        let same = rows
            .iter()
            .all(|&r| records[r].len() == records[rows[0]].len());
        let lines = at[*rows.first()?].0.start..at[*rows.last()?].0.end;
        // A blank row inside it would be lost: the lines hold more than its rows.
        let whole = rows.len() == rows[rows.len() - 1] - rows[0] + 1;
        (wide >= 2 && rows.len() >= 2 && same && whole).then(|| {
            let cells = rows.iter().map(|&r| records[r][..wide].to_vec()).collect();
            Grid::new(cells, Vec::new(), Source::DelimitedPart(sep, lines))
        })
    };
    if tables.len() > 1 {
        let found: Vec<Grid> = tables.iter().filter_map(grid).collect();
        if found.len() == tables.len() {
            return found;
        }
    }
    delimited_grid(text).into_iter().collect()
}

/// The tables of a text: its Markdown tables, or else the whole of it when it is a JSON
/// array of objects or comma- or tab-separated values.
pub(crate) fn tables_in(text: &str) -> Vec<Grid> {
    let found: Vec<Grid> = crate::filegen::placed(text)
        .into_iter()
        .filter_map(|p| match p.block {
            Block::Table(rows) => Some(Grid::new(rows, p.aligns, Source::Markdown(p.lines))),
            _ => None,
        })
        .collect();
    if !found.is_empty() {
        return found;
    }
    match json_grid(text) {
        Some(grid) => vec![grid],
        None => delimited_grids(text),
    }
}

/// What a format button puts on the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Heading(u8),
    Bold,
    Bullets,
    Numbers,
    Rule,
    Table,
}

/// The line the character at `at` stands on.
fn line_of(text: &str, at: usize) -> usize {
    text.chars().take(at).filter(|c| *c == '\n').count()
}

/// A line's indent and its words without a heading, list or number mark.
fn bare(line: &str) -> (&str, &str) {
    static MARK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^(#{1,6}|[-*+]|\d{1,9}[.)])[ \t]+").unwrap());
    let rest = line.trim_start();
    let indent = &line[..line.len() - rest.len()];
    let words = MARK.find(rest).map_or(rest, |m| &rest[m.end()..]);
    (indent, words)
}

/// `text` with `mark` put on what `sel` (characters) covers, and what is selected after:
/// a heading, list or numbers on its whole lines (taken off again when they all have it),
/// bold around its words, a rule or a new table after its line.
pub(crate) fn put_mark(
    text: &str,
    sel: Range<usize>,
    mark: Mark,
    lang: Lang,
) -> (String, Range<usize>) {
    let chars: Vec<char> = text.chars().collect();
    let a = sel.start.min(chars.len());
    let b = sel.end.clamp(a, chars.len());
    let collect = |part: &[char]| part.iter().collect::<String>();
    match mark {
        Mark::Bold => {
            let (before, words, after) = (
                collect(&chars[..a]),
                collect(&chars[a..b]),
                collect(&chars[b..]),
            );
            let n = words.chars().count();
            if n >= 4 && words.starts_with("**") && words.ends_with("**") {
                let inner = &words[2..words.len() - 2];
                (format!("{before}{inner}{after}"), a..a + n - 4)
            } else if a >= 2 && a < b && before.ends_with("**") && after.starts_with("**") {
                (
                    format!("{}{words}{}", &before[..before.len() - 2], &after[2..]),
                    a - 2..b - 2,
                )
            } else {
                (format!("{before}**{words}**{after}"), a + 2..b + 2)
            }
        }
        Mark::Rule | Mark::Table => {
            let end = chars[b..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(chars.len(), |i| b + i);
            let (head, tail) = (collect(&chars[..end]), collect(&chars[end..]));
            let block = if mark == Mark::Rule {
                "---".to_string()
            } else {
                let name = |n: usize| t(lang, "열 {n}").replace("{n}", &n.to_string());
                markdown_lines(
                    &[
                        vec![name(1), name(2), name(3)],
                        vec![String::new(); 3],
                        vec![String::new(); 3],
                    ],
                    &[],
                    true,
                )
                .join("\n")
            };
            let lead = if head.trim().is_empty() { "" } else { "\n\n" };
            let at = end + lead.chars().count();
            let len = block.chars().count();
            (format!("{head}{lead}{block}\n{tail}"), at..at + len)
        }
        Mark::Heading(_) | Mark::Bullets | Mark::Numbers => {
            let start = chars[..a]
                .iter()
                .rposition(|c| *c == '\n')
                .map_or(0, |i| i + 1);
            let b = if b > a && chars[b - 1] == '\n' {
                b - 1
            } else {
                b
            };
            let end = chars[b..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(chars.len(), |i| b + i);
            let span = collect(&chars[start..end.max(start)]);
            let lines: Vec<&str> = span.split('\n').collect();
            let filled = || lines.iter().filter(|l| !l.trim().is_empty());
            let every =
                |has: &dyn Fn(&str) -> bool| filled().count() > 0 && filled().all(|l| has(l));
            static NUMBERED: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"^\s*\d{1,9}\. ").unwrap());
            let mut n = 0;
            let new: Vec<String> = match mark {
                Mark::Heading(level) => {
                    let want = format!("{} ", "#".repeat(usize::from(level.clamp(1, 6))));
                    let on = every(&|l: &str| l.starts_with(&want));
                    lines
                        .iter()
                        .map(|l| match bare(l) {
                            _ if l.trim().is_empty() => l.to_string(),
                            (_, words) if on => words.to_string(),
                            (_, words) => format!("{want}{words}"),
                        })
                        .collect()
                }
                Mark::Bullets => {
                    let on = every(&|l: &str| l.trim_start().starts_with("- "));
                    lines
                        .iter()
                        .map(|l| match bare(l) {
                            _ if l.trim().is_empty() => l.to_string(),
                            (indent, words) if on => format!("{indent}{words}"),
                            (indent, words) => format!("{indent}- {words}"),
                        })
                        .collect()
                }
                _ => {
                    let on = every(&|l: &str| NUMBERED.is_match(l));
                    lines
                        .iter()
                        .map(|l| match bare(l) {
                            _ if l.trim().is_empty() => l.to_string(),
                            (indent, words) if on => format!("{indent}{words}"),
                            (indent, words) => {
                                n += 1;
                                format!("{indent}{n}. {words}")
                            }
                        })
                        .collect()
                }
            };
            let new = new.join("\n");
            let len = new.chars().count();
            (
                format!(
                    "{}{new}{}",
                    collect(&chars[..start]),
                    collect(&chars[end.max(start)..])
                ),
                start..start + len,
            )
        }
    }
}

/// The request that asks the model to change the whole text as told (R3).
pub(crate) fn fix_request(text: &str, ask: &str) -> String {
    format!(
        "Rewrite the text below as the instruction says. Answer with the whole corrected \
         text only: no explanation, no code fence around it. Keep its language, its \
         headings and lists, and its tables as Markdown tables.\n\nInstruction:\n{ask}\n\n\
         Text:\n{text}"
    )
}

/// A model's answer without the code fence it may have put around the whole of it.
fn unfenced(answer: &str, original: &str) -> String {
    let trimmed = answer.trim();
    if !original.trim_start().starts_with("```")
        && let Some(inner) = trimmed
            .strip_prefix("```")
            .and_then(|rest| rest.strip_suffix("```"))
    {
        let inner = inner.split_once('\n').map_or(inner, |(first, rest)| {
            if first.trim().chars().all(|c| c.is_ascii_alphanumeric()) {
                rest
            } else {
                inner
            }
        });
        return inner.trim_matches('\n').to_string();
    }
    trimmed.to_string()
}

/// The files a save node's output says it wrote (`[저장됨] path` in any language).
pub(crate) fn saved_files(output: &str) -> Vec<String> {
    let marks: Vec<String> = Lang::ALL
        .iter()
        .map(|l| t(*l, "[저장됨] {path}").replace("{path}", ""))
        .collect();
    output
        .lines()
        .filter_map(|line| {
            marks
                .iter()
                .find_map(|m| line.strip_prefix(m.as_str()))
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
        })
        .collect()
}

/// The saved file worth reading back: a workbook or document before the rest.
pub(crate) fn readable_file(output: &str) -> Option<String> {
    const ORDER: [&str; 10] = [
        "xlsx", "docx", "hwpx", "pptx", "md", "csv", "tsv", "txt", "json", "html",
    ];
    let files = saved_files(output);
    ORDER
        .iter()
        .find_map(|ext| {
            files.iter().find(|f| {
                std::path::Path::new(f)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            })
        })
        .cloned()
}

/// A saved file's text as the node's output would hold it: a workbook's sheets as
/// Markdown tables (its sheet of words first), a Word document with its headings, lists,
/// bold words and tables marked.
pub(crate) fn read_back(path: &str) -> Result<String, String> {
    if crate::media::is_network_path(path) {
        return Err(format!("'{path}': 네트워크·장치 경로는 쓸 수 없습니다"));
    }
    let bytes =
        crate::attach::read_capped(std::path::Path::new(path), crate::attach::max_bytes(path))?;
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "xlsx" => Ok(sheets_as_markdown(crate::attach::excel_sheets(&bytes)?)),
        "docx" => crate::attach::word_marked(&bytes),
        _ => crate::attach::text_of(path, &bytes),
    }
}

/// A workbook read back as Markdown: its sheet of words as its lines first, each other
/// sheet a table (under its name when there are several).
fn sheets_as_markdown(sheets: Vec<(String, bool, Vec<Vec<String>>)>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let words: Vec<String> = sheets
        .iter()
        .filter(|(_, words, _)| *words)
        .flat_map(|(_, _, rows)| rows.iter().map(|row| row.join(" ").trim_end().to_string()))
        .collect();
    let words = words.join("\n").trim().to_string();
    if !words.is_empty() {
        parts.push(words);
    }
    let tables: Vec<&(String, bool, Vec<Vec<String>>)> = sheets
        .iter()
        .filter(|(_, words, rows)| !*words && !rows.is_empty())
        .collect();
    for (name, _, rows) in &tables {
        let table = markdown_lines(rows, &[], true).join("\n");
        parts.push(if tables.len() > 1 {
            format!("### {name}\n\n{table}")
        } else {
            table
        });
    }
    parts.join("\n\n")
}

/// How much a text read back differs from what was saved: cells when both hold the same
/// number of tables, else lines.
pub(crate) fn change_summary(lang: Lang, before: &str, after: &str) -> String {
    let (old, new) = (tables_in(before), tables_in(after));
    let n = if !old.is_empty() && old.len() == new.len() {
        let cell = |g: &Grid, r: usize, c: usize| {
            g.rows
                .get(r)
                .and_then(|row| row.get(c))
                .map_or("", |s| s.as_str())
                .to_string()
        };
        old.iter()
            .zip(&new)
            .map(|(x, y)| {
                let (rows, cols) = (x.rows.len().max(y.rows.len()), x.cols().max(y.cols()));
                (0..rows)
                    .flat_map(|r| (0..cols).map(move |c| (r, c)))
                    .filter(|(r, c)| cell(x, *r, *c) != cell(y, *r, *c))
                    .count()
            })
            .sum::<usize>()
    } else {
        let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for line in before.lines().map(str::trim).filter(|l| !l.is_empty()) {
            *seen.entry(line).or_default() += 1;
        }
        let lines = after.lines().map(str::trim).filter(|l| !l.is_empty());
        let n = lines
            .filter(|line| match seen.get_mut(line) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    false
                }
                _ => true,
            })
            .count();
        if n == 0 {
            return t(lang, "바뀐 곳 없음").to_string();
        }
        return t(lang, "줄 {n}개 바뀜").replace("{n}", &n.to_string());
    };
    if n == 0 {
        t(lang, "바뀐 곳 없음").to_string()
    } else {
        t(lang, "칸 {n}개 바뀜").replace("{n}", &n.to_string())
    }
}

/// A column's name as a spreadsheet gives it: A … Z, AA ….
fn column_name(mut c: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

pub(crate) fn cell_id(r: usize, c: usize) -> egui::Id {
    egui::Id::unique(("edit-window-cell", r, c))
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// A change picked in a column's or a row's menu.
enum Op {
    Align(usize, CellAlign),
    InsertCol(usize),
    DeleteCol(usize),
    MoveCol(usize, bool),
    Sort(usize, bool),
    InsertRow(usize),
    DeleteRow(usize),
    MoveRow(usize, bool),
}

impl Grid {
    fn apply(&mut self, op: Op) {
        match op {
            Op::Align(c, a) => self.set_align(c, a),
            Op::InsertCol(at) => self.insert_col(at),
            Op::DeleteCol(at) => self.delete_col(at),
            Op::MoveCol(at, left) => self.move_col(at, left),
            Op::Sort(c, desc) => {
                // Picked again after cells changed, it sorts again.
                self.view = None;
                self.sort = Some((c, desc));
            }
            Op::InsertRow(at) => self.insert_row(at),
            Op::DeleteRow(at) => self.delete_row(at),
            Op::MoveRow(at, up) => self.move_row(at, up),
        }
    }

    /// Draws the cells, every one typed in: only the rows on screen.
    fn draw(&mut self, ui: &mut egui::Ui, lang: Lang) {
        // A range pasted into a cell fills the cells from it on, not the one cell.
        if let Some((r, c)) = self.focused
            && ui.memory(|m| m.focused()) == Some(cell_id(r, c))
        {
            let pasted = ui.ctx().input_mut(|i| {
                let mut got = None;
                i.events.retain(|e| match e {
                    egui::Event::Paste(s) if s.trim_end().contains(['\t', '\n']) => {
                        got = Some(s.clone());
                        false
                    }
                    _ => true,
                });
                got
            });
            if let Some(text) = pasted {
                self.paste(r, c, &text);
            }
        }
        let cols = self.cols();
        let widths: Vec<f32> = (0..cols)
            .map(|c| {
                let chars = self
                    .rows
                    .iter()
                    .take(200)
                    .map(|row| row[c].chars().count())
                    .max()
                    .unwrap_or(0);
                (chars as f32 * 8.0 + 16.0).clamp(56.0, 280.0)
            })
            .collect();
        let margin = egui::Margin::symmetric(4, 2);
        let row_h = ui.spacing().interact_size.y + 4.0;
        let order = self.view();
        let mut ops: Vec<Op> = Vec::new();
        let mut focused = None;
        let mut next: Option<usize> = None;
        let mut scroll = egui::ScrollArea::both()
            .id_salt("edit-window-grid")
            .auto_shrink([false, false]);
        if let Some((r, _)) = self.go_to {
            let at = order.iter().position(|x| *x == r).unwrap_or(0) + 1;
            if !self.shown.contains(&at) {
                scroll = scroll.vertical_scroll_offset((at as f32 - 2.0).max(0.0) * row_h);
            }
        }
        let header = self.header;
        scroll.show_rows(ui, row_h, order.len() + 1, |ui, shown| {
            self.shown = shown.clone();
            for at in shown {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if at == 0 {
                        ui.add_sized([ROW_HEAD_W, row_h - 4.0], egui::Label::new(""));
                        for (c, w) in widths.iter().enumerate() {
                            let head = ui.add_sized(
                                [*w + 8.0, row_h - 4.0],
                                egui::Button::new(column_name(c)).small(),
                            );
                            egui::Popup::menu(&head)
                                .show(|ui| column_menu(ui, lang, c, self.aligns[c], &mut ops));
                        }
                        return;
                    }
                    let r = order[at - 1];
                    let num = ui.add_sized(
                        [ROW_HEAD_W, row_h - 4.0],
                        egui::Button::new((r + 1).to_string()).small(),
                    );
                    egui::Popup::menu(&num).show(|ui| row_menu(ui, lang, r, &mut ops));
                    for (c, w) in widths.iter().enumerate() {
                        let align = match self.aligns[c] {
                            CellAlign::Center => egui::Align2::CENTER_CENTER,
                            CellAlign::Right => egui::Align2::RIGHT_CENTER,
                            _ => egui::Align2::LEFT_CENTER,
                        };
                        let mut edit = egui::TextEdit::singleline(&mut self.rows[r][c])
                            .id(cell_id(r, c))
                            .margin(margin)
                            .desired_width(*w)
                            .align(align);
                        if header && r == 0 {
                            edit = edit.font(egui::TextStyle::Button);
                        }
                        let resp = ui.add(edit).own_undo();
                        if resp.gained_focus() {
                            self.begin_typing(r, c);
                        }
                        if resp.changed() {
                            self.dirty = true;
                        }
                        if resp.has_focus() || resp.lost_focus() {
                            focused = Some((r, c));
                            let (down, up) = ui.input(|i| {
                                (
                                    i.key_pressed(egui::Key::ArrowDown)
                                        || i.key_pressed(egui::Key::Enter),
                                    i.key_pressed(egui::Key::ArrowUp),
                                )
                            });
                            if down {
                                next = Some(at + 1);
                            } else if up {
                                next = at.checked_sub(1);
                            }
                            if next.is_some() {
                                self.go_to = next
                                    .filter(|n| (1..=order.len()).contains(n))
                                    .map(|n| (order[n - 1], c));
                            }
                        }
                        if resp.lost_focus()
                            && self.typing.as_ref().is_some_and(|t| (t.0, t.1) == (r, c))
                        {
                            self.settle_typing();
                        }
                        if self.go_to == Some((r, c)) && next.is_none() {
                            // The cell never says it gained the focus it is given here, so
                            // what was typed in it made no step to undo (12-22, L12).
                            self.begin_typing(r, c);
                            resp.request_focus();
                            self.go_to = None;
                        }
                    }
                });
            }
        });
        self.focused = focused.or(self.focused.filter(|_| self.go_to.is_some()));
        for op in ops {
            self.apply(op);
        }
    }
}

fn column_menu(ui: &mut egui::Ui, lang: Lang, c: usize, align: CellAlign, ops: &mut Vec<Op>) {
    for (a, label) in [
        (CellAlign::Auto, "자동"),
        (CellAlign::Left, "왼쪽"),
        (CellAlign::Center, "가운데"),
        (CellAlign::Right, "오른쪽"),
    ] {
        if ui.selectable_label(align == a, t(lang, label)).clicked() {
            ops.push(Op::Align(c, a));
        }
    }
    ui.separator();
    if ui.button(t(lang, "왼쪽에 열 추가")).clicked() {
        ops.push(Op::InsertCol(c));
    }
    if ui.button(t(lang, "오른쪽에 열 추가")).clicked() {
        ops.push(Op::InsertCol(c + 1));
    }
    if ui.button(t(lang, "열을 왼쪽으로")).clicked() {
        ops.push(Op::MoveCol(c, true));
    }
    if ui.button(t(lang, "열을 오른쪽으로")).clicked() {
        ops.push(Op::MoveCol(c, false));
    }
    if ui.button(t(lang, "열 삭제")).clicked() {
        ops.push(Op::DeleteCol(c));
    }
    ui.separator();
    if ui.button(t(lang, "작은 값부터 정렬")).clicked() {
        ops.push(Op::Sort(c, false));
    }
    if ui.button(t(lang, "큰 값부터 정렬")).clicked() {
        ops.push(Op::Sort(c, true));
    }
}

fn row_menu(ui: &mut egui::Ui, lang: Lang, r: usize, ops: &mut Vec<Op>) {
    if ui.button(t(lang, "위에 행 추가")).clicked() {
        ops.push(Op::InsertRow(r));
    }
    if ui.button(t(lang, "아래에 행 추가")).clicked() {
        ops.push(Op::InsertRow(r + 1));
    }
    if ui.button(t(lang, "행을 위로")).clicked() {
        ops.push(Op::MoveRow(r, true));
    }
    if ui.button(t(lang, "행을 아래로")).clicked() {
        ops.push(Op::MoveRow(r, false));
    }
    if ui.button(t(lang, "행 삭제")).clicked() {
        ops.push(Op::DeleteRow(r));
    }
}

/// What a button of the window asked for, done once its drawing is over.
enum Act {
    Apply,
    Cancel,
    Close,
    Ai,
    RunAfter,
    /// Throws the changes away and opens what is there now.
    Reopen,
}

impl App {
    /// Opens the editor on a node's output or an approval's draft (brought forward when it
    /// is open on it already). A draft being corrected is not approved on its own.
    pub(crate) fn open_edit(&mut self, target: Target) {
        if let Some(w) = self.edit_win.as_mut()
            && w.target == target
        {
            w.raise = true;
            return;
        }
        if self.edit_in_the_way() {
            return;
        }
        let text = match target {
            Target::Output(id) => self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.output.clone()),
            Target::Draft(id) => self.approvals.get(&id).map(|a| a.1.clone()),
        };
        let Some(text) = text else {
            return;
        };
        if let Target::Draft(id) = target {
            self.pause_auto_approve(id);
        }
        self.edit_win = Some(EditWin::new(target, text));
    }

    /// Whether an open correction holds changes a new one would throw away; says so.
    fn edit_in_the_way(&mut self) -> bool {
        let lang = self.config.lang;
        let Some(w) = self.edit_win.as_mut().filter(|w| w.changed()) else {
            return false;
        };
        w.raise = true;
        self.status = t(lang, "고치던 창을 먼저 적용하거나 닫으세요.").to_string();
        true
    }

    /// R2: the file a save node wrote, read back after it was changed in Excel or Word,
    /// opened in the editor to apply as the node's output. The line naming the file stays
    /// at its end, so it can be read back again.
    pub(crate) fn open_read_back(&mut self, id: usize) {
        let lang = self.config.lang;
        if self.edit_in_the_way() {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let Some(path) = readable_file(&node.output)
            .or_else(|| node.prev_output.as_deref().and_then(readable_file))
        else {
            self.status = t(lang, "다시 읽을 저장 파일이 없습니다.").to_string();
            return;
        };
        let text = match read_back(&path) {
            Ok(text) => text,
            Err(e) => {
                self.status = t(lang, "다시 읽지 못했습니다: {e}")
                    .replace("{e}", &crate::i18n::translated(lang, &e));
                return;
            }
        };
        let saved: Vec<String> = node
            .inputs
            .iter()
            .filter_map(|i| self.nodes.iter().find(|n| n.id == *i))
            .map(|n| n.output.clone())
            .collect();
        let change = change_summary(lang, &saved.join("\n\n"), &text);
        let mark = t(lang, "[저장됨] {path}").replace("{path}", &path);
        let output = node.output.clone();
        let mut w = EditWin::new(Target::Output(id), output);
        w.text = format!("{}\n\n{mark}", text.trim_end());
        w.read_back = Some(
            t(lang, "저장한 파일에서 읽었습니다: {path} · {change}")
                .replace("{path}", &path)
                .replace("{change}", &change),
        );
        self.edit_win = Some(w);
    }

    /// The nodes after `id` that would run again, not counting `id`.
    pub(crate) fn after_count(&self, id: usize) -> usize {
        crate::runctl::downstream(&self.nodes, id)
            .into_iter()
            .filter(|d| *d != id)
            .count()
    }

    /// Runs the nodes after `id` and not `id`: they read its output as it stands, a
    /// corrected one too.
    pub(crate) fn run_after(&mut self, id: usize) -> bool {
        let wanted: Vec<usize> = crate::runctl::downstream(&self.nodes, id)
            .into_iter()
            .filter(|d| *d != id)
            .collect();
        if wanted.is_empty() {
            self.status = t(self.config.lang, "이 노드 뒤에 실행할 노드가 없습니다.").to_string();
            return false;
        }
        self.run_ids(wanted)
    }

    /// Puts the corrected text where it came from: a node's output (the AI's answer kept
    /// as its previous output, the first time), or an approval's draft. When that was
    /// replaced while the window was open, asks first: applied again, it goes in.
    pub(crate) fn apply_edit(&mut self) {
        let lang = self.config.lang;
        let now = self.edit_win.as_ref().and_then(|w| match w.target {
            Target::Output(id) => self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.output.as_str()),
            Target::Draft(id) => self.approvals.get(&id).map(|a| a.1.as_str()),
        });
        let replaced = match (&self.edit_win, now) {
            (Some(w), Some(now)) => w.original != now,
            _ => false,
        };
        let Some(w) = self.edit_win.as_mut() else {
            return;
        };
        w.sync();
        if replaced && !w.stale && w.text != w.original {
            w.stale = true;
            w.raise = true;
            self.status = t(lang, "고치는 동안 새 답이 나와 아직 넣지 않았습니다.").to_string();
            return;
        }
        let (target, text) = (w.target, w.text.clone());
        // Nothing was changed here: a new answer that came while the window was open stays
        // (12-22, L9: the old text was written over it).
        if replaced && !w.stale {
            self.status = t(lang, "바뀐 것이 없습니다.").to_string();
            self.edit_win = None;
            return;
        }
        match target {
            Target::Output(id) => {
                let Some(old) = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| n.output.clone())
                else {
                    self.edit_win = None;
                    return;
                };
                if self.pending.contains_key(&id) {
                    self.status = t(lang, "실행 중입니다").to_string();
                    return;
                }
                if old == text {
                    self.status = t(lang, "바뀐 것이 없습니다.").to_string();
                    self.edit_win = None;
                    return;
                }
                self.push_undo();
                if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                    if !node.output_edited && !old.is_empty() {
                        node.prev_output = Some(old);
                    }
                    node.output = text;
                    node.output_edited = true;
                }
                self.mark_dirty();
                let after = self.after_count(id);
                self.status = if after == 0 {
                    t(lang, "고친 출력을 넣었습니다.").to_string()
                } else {
                    t(
                        lang,
                        "고친 출력을 넣었습니다. 뒤 노드 {n}개는 고치기 전 출력으로 만들어졌습니다 — '뒤 노드만 실행'으로 다시 만드세요.",
                    )
                    .replace("{n}", &after.to_string())
                };
            }
            Target::Draft(id) => match self.approvals.get_mut(&id) {
                Some(waiting) => {
                    waiting.1 = text;
                    self.status = t(lang, "고친 글을 승인 초안에 넣었습니다.").to_string();
                }
                None => {
                    self.status = t(lang, "승인 대기가 끝나 초안에 넣지 못했습니다.").to_string();
                }
            },
        }
        self.edit_win = None;
    }

    /// The app closes, or another canvas takes this one's place, with a correction still
    /// open: it stays with its node as the text "put back my correction" offers. It was
    /// gone without a word (12-22, L8).
    pub(crate) fn keep_open_edit(&mut self) {
        if self.keep_edit_words() {
            self.mark_dirty();
        }
    }

    /// Keeps the open correction's text with its node, and what the node kept before it for
    /// when the window closes (`tend_draft`). Whether that changed the node.
    pub(crate) fn keep_edit_words(&mut self) -> bool {
        let Some(w) = self.edit_win.as_mut() else {
            return false;
        };
        if !w.changed() {
            return false;
        }
        w.sync();
        let (id, text) = (w.target.node(), w.text.clone());
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        let before = match self.draft.take() {
            Some(d) if d.node == id => d.before,
            _ => node.kept_edit.clone(),
        };
        let keep = node.output != text
            && !text.trim().is_empty()
            && node.kept_edit.as_ref() != Some(&text);
        if keep {
            node.kept_edit = Some(text.clone());
        }
        self.draft = Some(crate::closing::Draft {
            node: id,
            text,
            before,
            at: std::time::Instant::now(),
        });
        keep
    }

    /// R3: asks the node's AI to change the whole text as told. The demo model cannot (it
    /// answered with its own words, and they took the text's place), and a correction
    /// that would cost more than a run may is not sent.
    pub(crate) fn spawn_edit_ai(&mut self) {
        let lang = self.config.lang;
        let Some(id) = self.edit_win.as_ref().map(|w| w.target.node()) else {
            return;
        };
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let provider = self.node_provider(node);
        let client = self.node_client(node);
        let model = self.node_model(node);
        let max_tokens = node.max_tokens;
        let long = match self.edit_win.as_mut() {
            Some(w) => {
                w.sync();
                crate::estimate::rough_tokens(&w.text)
            }
            None => return,
        };
        let over = self.call_over_limit(provider, &model, long, long);
        let Some(w) = self.edit_win.as_mut() else {
            return;
        };
        let ask = w.ask.trim().to_string();
        if ask.is_empty() || w.ai.is_some() {
            return;
        }
        if provider == crate::store::Provider::Mock {
            w.note = t(
                lang,
                "데모(Mock) 모델은 글을 고치지 못합니다. 설정에서 AI를 연결한 뒤 쓰세요.",
            )
            .to_string();
            return;
        }
        let prompt = fix_request(&w.text, &ask);
        if let Some(over) = over {
            w.note = over;
            return;
        }
        // The whole text comes back: a limit set for a short answer would cut it.
        let max_tokens = max_tokens.map(|m| m.max((long * 3 / 2 + 500).min(64_000) as u32));
        let req = crate::llm::LlmRequest::new(prompt, vec![], model.clone()).with_options(
            Some(0.2),
            max_tokens,
            String::new(),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let rx = crate::run::spawn_job_pub("job-edit-fix".to_string(), move || {
            let mut go = |_: &str| !stopped.load(Ordering::Relaxed);
            let first = client.generate_stream(&req, &mut go);
            let out = crate::llm::ask_again(client.as_ref(), &req, first, |r| {
                client.generate_stream(r, &mut go)
            });
            JobResult::from_llm(out, &model)
        });
        w.offer = None;
        w.ai = Some(AiFix {
            rx,
            sent: w.text.clone(),
            stop,
        });
        w.note = t(lang, "AI가 고치는 중…").to_string();
    }

    /// Takes the AI's corrected text when it has come. What it cost goes on the node, used
    /// or not. An answer cut off at the output limit is not put in (the rest of the text
    /// would be gone), and one that comes after more typing is asked about.
    pub(crate) fn poll_edit_ai(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(w) = self.edit_win.as_mut() else {
            return;
        };
        let Some(fix) = &w.ai else {
            return;
        };
        let got = match fix.rx.try_recv() {
            Ok(got) => got,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                JobResult::Error(crate::run::JobError::Other("작업이 중단됨".to_string()))
            }
        };
        let Some(fix) = w.ai.take() else {
            return;
        };
        w.sync();
        let typed = w.text != fix.sent;
        let id = w.target.node();
        let mut spent = None;
        match got {
            JobResult::Text(text) | JobResult::Llm { text, .. } if text.trim().is_empty() => {
                w.note = t(lang, "AI로 고치지 못했습니다: {e}").replace("{e}", t(lang, "빈 응답"));
            }
            JobResult::Text(text) => w.take_fix(text, typed, lang),
            JobResult::Llm { text, usage, model } => {
                if usage.is_some_and(|u| u.cut > 0) {
                    w.note = t(
                        lang,
                        "AI 답이 출력 한도에서 잘려 넣지 않았습니다. 노드의 최대 토큰을 늘리거나 글을 나누어 고치세요.",
                    )
                    .to_string();
                } else {
                    w.take_fix(text, typed, lang);
                }
                spent = usage.map(|u| (u, model));
            }
            JobResult::Error(e) => {
                w.note = t(lang, "AI로 고치지 못했습니다: {e}").replace("{e}", &e.display(lang));
                spent = e.billed().map(|u| (u, String::new()));
            }
            JobResult::Priced { .. } => {}
        }
        let Some((mut usage, model)) = spent else {
            return;
        };
        // The node's own answer was not cut.
        usage.cut = 0;
        let Some(at) = self.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        let model = if model.is_empty() {
            self.node_model(&self.nodes[at])
        } else {
            model
        };
        let cost = crate::pricing::cost(&model, &usage, chrono::Utc::now());
        if let Some(w) = self.edit_win.as_mut() {
            w.note = format!(
                "{} · {} · {}",
                w.note,
                crate::pricing::format_tokens(&usage),
                crate::pricing::format_cost(cost)
            );
        }
        self.add_node_spend(id, usage, cost);
    }

    /// The editor's window title.
    pub(crate) fn edit_window_title(&self) -> String {
        let lang = self.config.lang;
        let title = self
            .edit_win
            .as_ref()
            .and_then(|w| self.nodes.iter().find(|n| n.id == w.target.node()))
            .map(|n| n.title.clone())
            .unwrap_or_default();
        t(lang, "고치기 — {title}").replace("{title}", &title)
    }

    /// Esc and the window's close button: closed at once when nothing changed, else asked
    /// first (Esc again, or "keep editing", goes back to it).
    pub(crate) fn edit_window_keys(&mut self, vctx: &egui::Context, inner: bool) {
        let Some(w) = self.edit_win.as_mut() else {
            return;
        };
        if std::mem::take(&mut w.raise) {
            vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let (close, esc) = vctx.input(|i| {
            (
                i.viewport().close_requested(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if close {
            if w.changed() && !w.discard {
                w.discard = true;
                vctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.edit_win = None;
            }
        } else if esc && !inner {
            if w.discard {
                w.discard = false;
            } else if w.changed() {
                w.discard = true;
            } else {
                self.edit_win = None;
            }
        }
    }

    /// The editor's contents.
    pub(crate) fn render_edit_window(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        let Some(target) = self.edit_win.as_ref().map(|w| w.target) else {
            return;
        };
        let alive = match target {
            Target::Output(id) => self.nodes.iter().any(|n| n.id == id),
            Target::Draft(id) => self.approvals.contains_key(&id),
        };
        if !alive {
            self.edit_win = None;
            return;
        }
        self.poll_edit_ai(ctx);
        let id = target.node();
        let title = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let after = match target {
            Target::Output(_) => self.after_count(id),
            Target::Draft(_) => 0,
        };
        let design = self.file_design();
        let mut status: Option<String> = None;
        let mut act: Option<Act> = None;
        let Some(w) = self.edit_win.as_mut() else {
            return;
        };
        let what = match target {
            Target::Output(_) => t(lang, "출력"),
            Target::Draft(_) => t(lang, "승인 초안"),
        };
        let chars = t(lang, "{n}자").replace("{n}", &w.text.chars().count().to_string());
        crate::gui::window_header(
            ui,
            &pal,
            crate::gui::Icon::Doc,
            &title,
            &format!("{what} · {chars}"),
            |_| {},
        );
        if let Some(line) = &w.read_back {
            ui.label(subtle(line.as_str()));
        }
        if w.discard {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(t(lang, "고친 내용을 버릴까요?")).strong());
                if ui.button(t(lang, "버리기")).clicked() {
                    act = Some(Act::Close);
                }
                if ui.button(t(lang, "계속 고치기")).clicked() {
                    w.discard = false;
                }
            });
        }
        if w.stale {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(t(
                        lang,
                        "고치는 동안 이 노드가 새 답을 받았습니다. 적용하면 새 답은 '이전 출력'으로 갑니다.",
                    ))
                    .strong(),
                );
                if ui.button(t(lang, "그래도 적용")).clicked() {
                    act = Some(Act::Apply);
                }
                if ui.button(t(lang, "버리고 새 답 보기")).clicked() {
                    act = Some(Act::Reopen);
                }
            });
        }
        if w.offer.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui.button(t(lang, "AI가 고친 글로 바꾸기")).clicked()
                    && let Some(text) = w.offer.take()
                {
                    w.replace_text(text);
                    w.note.clear();
                }
                if ui.button(t(lang, "지금 글 두기")).clicked() {
                    w.offer = None;
                    w.note.clear();
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let apply = theme_button(ui, t(lang, "적용"), pal.accent).on_hover_text(match target {
                Target::Output(_) => t(
                    lang,
                    "고친 글을 이 노드의 출력으로 넣습니다 (AI 답은 '이전 출력'에 남습니다)",
                ),
                Target::Draft(_) => t(lang, "고친 글을 승인 초안으로 넣습니다"),
            });
            if apply.clicked() {
                act = Some(Act::Apply);
            }
            if ui.button(t(lang, "취소")).clicked() {
                act = Some(Act::Cancel);
            }
            if after > 0
                && !w.changed()
                && self_edited(&self.nodes, id)
                && ui
                    .button(t(lang, "뒤 노드만 실행"))
                    .on_hover_text(t(
                        lang,
                        "이 노드는 다시 실행하지 않고, 고친 출력으로 뒤 노드만 실행합니다",
                    ))
                    .clicked()
            {
                act = Some(Act::RunAfter);
            }
            ui.separator();
            let mut tab = w.tab;
            ui.selectable_value(&mut tab, Tab::Text, t(lang, "글"));
            ui.selectable_value(&mut tab, Tab::Table, t(lang, "표"));
            w.show_tab(tab);
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut w.ask)
                    .id(egui::Id::unique("edit-window-ask"))
                    .hint_text(t(lang, "AI에게 고칠 내용 (예: 인상률 열을 추가해)"))
                    .desired_width(240.0),
            );
            let can_ask = !w.ask.trim().is_empty() && w.ai.is_none();
            if ui
                .add_enabled(can_ask, egui::Button::new(t(lang, "AI로 고치기")))
                .on_hover_text(t(
                    lang,
                    "지금 글과 지시를 이 노드의 AI에게 보내 전체를 고쳐 받습니다",
                ))
                .clicked()
            {
                act = Some(Act::Ai);
            }
            if w.ai.is_some() {
                ui.spinner();
                if ui.button(t(lang, "중지")).clicked() {
                    w.ai = None;
                    w.note.clear();
                }
            }
        });
        if !w.note.is_empty() {
            ui.label(subtle(w.note.as_str()));
        }
        ui.separator();
        match w.tab {
            Tab::Text => text_tab(ui, w, lang, &pal, &design, &title),
            Tab::Table => status = table_tab(ui, w, lang),
        }
        if let Some(s) = status {
            self.status = s;
        }
        match act {
            Some(Act::Apply) => self.apply_edit(),
            Some(Act::Cancel) => {
                if let Some(w) = self.edit_win.as_mut()
                    && w.changed()
                {
                    w.discard = true;
                } else {
                    self.edit_win = None;
                }
            }
            Some(Act::Close) => self.edit_win = None,
            Some(Act::Ai) => self.spawn_edit_ai(),
            Some(Act::RunAfter) => {
                self.run_after(id);
            }
            Some(Act::Reopen) => {
                self.edit_win = None;
                self.open_edit(target);
            }
            None => {}
        }
    }
}

impl App {
    /// Puts the last hand-corrected output back in place of the answer a run made since
    /// (that answer becomes the previous output).
    pub(crate) fn put_back_edit(&mut self, id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&id)
            || !self
                .nodes
                .iter()
                .any(|n| n.id == id && n.kept_edit.is_some())
        {
            return;
        }
        self.push_undo();
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id)
            && let Some(text) = node.kept_edit.take()
        {
            let answer = std::mem::replace(&mut node.output, text);
            if !answer.is_empty() {
                node.prev_output = Some(answer);
            }
            node.output_edited = true;
        }
        self.mark_dirty();
        self.status = t(lang, "고친 글을 다시 넣었습니다.").to_string();
    }
}

fn self_edited(nodes: &[crate::node::PromptNode], id: usize) -> bool {
    nodes.iter().any(|n| n.id == id && n.output_edited)
}

/// The text tab: format buttons over the text, the page it makes beside it.
fn text_tab(
    ui: &mut egui::Ui,
    w: &mut EditWin,
    lang: Lang,
    pal: &crate::theme::Palette,
    design: &crate::reportdesign::Design,
    title: &str,
) {
    let id = egui::Id::unique("edit-window-text");
    if std::mem::take(&mut w.fresh) {
        crate::gui::forget_undo(ui.ctx(), id);
    }
    let mut mark = None;
    ui.horizontal_wrapped(|ui| {
        for (label, m) in [
            ("제목 1", Mark::Heading(1)),
            ("제목 2", Mark::Heading(2)),
            ("제목 3", Mark::Heading(3)),
            ("굵게", Mark::Bold),
            ("글머리표", Mark::Bullets),
            ("번호 목록", Mark::Numbers),
            ("표 넣기", Mark::Table),
            ("구분선", Mark::Rule),
        ] {
            if ui.button(t(lang, label)).clicked() {
                mark = Some(m);
            }
        }
        if ui
            .add_enabled(!w.before.is_empty(), egui::Button::new(t(lang, "되돌리기")))
            .clicked()
        {
            w.undo_text();
        }
    });
    if let Some(m) = mark {
        w.mark(m, lang);
        if w.tab == Tab::Table {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(w.sel.start),
                egui::text::CCursor::new(w.sel.end),
            )));
        state.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let h = ui.available_height();
    ui.columns(2, |cols| {
        egui::ScrollArea::vertical()
            .id_salt("edit-window-text-scroll")
            .max_height(h)
            .auto_shrink([false, false])
            .show(&mut cols[0], |ui| {
                let out = egui::TextEdit::multiline(&mut w.text)
                    .id(id)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(24)
                    .show(ui);
                if let Some(r) = out.cursor_range {
                    let [a, b] = r.sorted_cursors();
                    w.sel = a.index.0..b.index.0;
                }
            });
        egui::ScrollArea::vertical()
            .id_salt("edit-window-preview")
            .max_height(h)
            .auto_shrink([false, false])
            .show(&mut cols[1], |ui| {
                let hash = text_hash(&w.text);
                if w.parsed.as_ref().map(|p| p.0) != Some(hash) {
                    w.parsed = Some((hash, crate::reportview::sections(&w.text, t(lang, "개요"))));
                }
                if let Some((_, parsed)) = &w.parsed {
                    crate::reportview::show_parsed(
                        ui,
                        pal,
                        &crate::reportview::Report {
                            fallback_title: title,
                            byline: "",
                            facts: &[],
                            sources: &[],
                            words: [
                                t(lang, "개요"),
                                t(lang, "항목"),
                                t(lang, "내용"),
                                t(lang, "출처"),
                                "#",
                                t(lang, "제목"),
                                t(lang, "날짜"),
                                t(lang, "주소"),
                            ],
                            size: 14.0,
                            design: Some(design),
                        },
                        parsed,
                    );
                }
            });
    });
}

/// The table tab: which table, its header and order, and its cells. What it says for the
/// status line comes back.
fn table_tab(ui: &mut egui::Ui, w: &mut EditWin, lang: Lang) -> Option<String> {
    let mut status = None;
    if w.grid.is_none() {
        ui.label(t(
            lang,
            "이 글에는 표가 없습니다. '표 넣기'로 새 표를 만들 수 있습니다.",
        ));
        if ui.button(t(lang, "표 넣기")).clicked() {
            let end = w.text.chars().count();
            w.sel = end..end;
            w.mark(Mark::Table, lang);
        }
        return None;
    }
    let mut pick = None;
    let mut keep_order = false;
    let mut copy = None;
    let mut undo = false;
    if let Some(g) = w.grid.as_mut() {
        ui.horizontal_wrapped(|ui| {
            let size = |(r, c): (usize, usize)| {
                t(lang, "표 {r}행 × {c}열")
                    .replace("{r}", &r.to_string())
                    .replace("{c}", &c.to_string())
            };
            if w.tables.len() > 1 {
                let name =
                    |i: usize| format!("{} {} · {}", t(lang, "표"), i + 1, size(w.tables[i]));
                egui::ComboBox::from_id_salt("edit-window-table-pick")
                    .selected_text(name(w.table_index))
                    .show_ui(ui, |ui| {
                        for i in 0..w.tables.len() {
                            if ui.selectable_label(i == w.table_index, name(i)).clicked() {
                                pick = Some(i);
                            }
                        }
                    });
            } else {
                ui.label(size((g.rows.len(), g.cols())));
            }
            let mut header = g.header;
            if ui
                .add_enabled(
                    !g.is_json(),
                    egui::Checkbox::new(&mut header, t(lang, "첫 행은 머리글")),
                )
                .changed()
            {
                g.set_header(header);
            }
            if let Some((c, desc)) = g.sort {
                ui.label(subtle(format!(
                    "{} {}",
                    column_name(c),
                    if desc { "▼" } else { "▲" }
                )));
                if ui.button(t(lang, "정렬한 순서로 바꾸기")).clicked() {
                    keep_order = true;
                }
                if ui.button(t(lang, "정렬 해제")).clicked() {
                    g.sort = None;
                }
            }
            if ui.button(t(lang, "표 복사 (엑셀용)")).clicked() {
                copy = Some(g.tsv());
            }
            if ui
                .add_enabled(
                    g.can_undo() || !w.before.is_empty(),
                    egui::Button::new(t(lang, "되돌리기")),
                )
                .clicked()
            {
                undo = true;
            }
        });
        ui.label(subtle(t(
            lang,
            "엑셀에서 복사한 범위를 칸에 붙여 넣을 수 있습니다 · Enter·↑↓로 칸 이동 · 열 이름·행 번호를 누르면 메뉴",
        )));
        // Ctrl+Z with no cell typed in takes back the last change of the table.
        let typing = ui.memory(|m| m.focused().is_some());
        if !typing
            && ui.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Z,
                ))
            })
        {
            undo = true;
        }
        if keep_order {
            g.keep_order();
        }
        if !undo {
            g.draw(ui, lang);
        }
    }
    if let Some(text) = copy {
        ui.ctx().copy_text(text);
        status = Some(t(lang, "표를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다.").to_string());
    }
    if undo {
        let grid_undid = w.grid.as_mut().is_some_and(Grid::undo);
        if !grid_undid {
            w.undo_text();
        }
    }
    if let Some(i) = pick {
        w.pick_table(i);
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::headless_app;

    const ANSWER: &str = "# 메뉴 검토\n\n앞 글입니다.\n\n| 메뉴 | 가격 |\n|---|--:|\n| 라떼 | 4,500 |\n| 콜드브루 | 5,000 |\n\n가운데 글.\n\n| 지점 | 매출 |\n|---|---|\n| 강남 | 100 |\n\n뒤 글.\n";

    /// T1: a table changed in the grid goes back on its own lines; the words before and
    /// after it and the other table stay as they were.
    #[test]
    fn a_table_goes_back_on_its_own_lines() {
        let mut found = tables_in(ANSWER);
        assert_eq!(found.len(), 2);
        let mut g = found.remove(0);
        assert_eq!(g.source, Source::Markdown(4..8));
        assert_eq!(g.aligns, [CellAlign::Auto, CellAlign::Right]);
        g.rows[1][1] = "4,800".to_string();
        g.insert_row(3);
        g.rows[3] = vec!["바닐라 | 라떼".to_string(), "5,200".to_string()];
        g.insert_col(2);
        g.rows[0][2] = "비고".to_string();
        let text = g.put(ANSWER);
        assert_eq!(
            text,
            "# 메뉴 검토\n\n앞 글입니다.\n\n| 메뉴 | 가격 | 비고 |\n|---|---:|---|\n| 라떼 | 4,800 |  |\n| 콜드브루 | 5,000 |  |\n| 바닐라 \\| 라떼 | 5,200 |  |\n\n가운데 글.\n\n| 지점 | 매출 |\n|---|---|\n| 강남 | 100 |\n\n뒤 글.\n"
        );
        assert_eq!(
            g.source,
            Source::Markdown(4..9),
            "the table's lines move with it"
        );
        // Read again, the table is the grid it was written from.
        let again = tables_in(&text);
        assert_eq!(again[0].rows, g.rows);
        assert_eq!(again[1].rows, [["지점", "매출"], ["강남", "100"]]);
        // The second table, put back after the first grew, finds its own lines.
        let mut second = again.into_iter().nth(1).unwrap();
        second.rows[1][1] = "120".to_string();
        let text = second.put(&text);
        assert!(
            text.contains("| 강남 | 120 |\n\n뒤 글.\n") && text.contains("| 콜드브루 | 5,000 |  |"),
            "{text}"
        );
    }

    #[test]
    fn grid_rows_and_columns_move_and_come_back() {
        let mut g = Grid::new(
            vec![
                vec!["a".into(), "b".into()],
                vec!["1".into(), "2".into()],
                vec!["3".into(), "4".into()],
            ],
            Vec::new(),
            Source::Delimited(','),
        );
        g.move_row(2, true);
        assert_eq!(g.rows[1], ["3", "4"]);
        g.move_col(1, true);
        assert_eq!(g.rows[0], ["b", "a"]);
        g.set_align(0, CellAlign::Center);
        g.delete_col(1);
        assert_eq!(g.rows, [["b"], ["4"], ["2"]]);
        g.delete_col(0);
        assert_eq!(g.cols(), 1, "the last column stays");
        g.delete_row(0);
        g.delete_row(0);
        g.delete_row(0);
        assert_eq!(g.rows.len(), 1, "the last row stays");
        for _ in 0..4 {
            assert!(g.undo());
        }
        assert_eq!(g.rows[0], ["b", "a"], "back to before the alignment");
        assert_eq!(g.aligns, [CellAlign::Auto, CellAlign::Auto]);
        assert!(g.undo() && g.undo());
        assert_eq!(g.rows, [["a", "b"], ["1", "2"], ["3", "4"]]);
        assert!(!g.undo());
    }

    /// A range copied from Excel fills the cells from the one pasted in, growing the
    /// table; a quoted cell keeps its line break. Copied out, no cell runs as a formula.
    #[test]
    fn excel_ranges_paste_in_and_copy_out() {
        let mut g = tables_in("| a | b |\n|---|---|\n| 1 | 2 |").remove(0);
        g.paste(1, 1, "x\ty\tz\r\n\"two\nlines\"\tw\r\n");
        assert_eq!(
            g.rows,
            [
                ["a", "b", "", ""],
                ["1", "x", "y", "z"],
                ["", "two\nlines", "w", ""]
            ]
        );
        assert_eq!(g.aligns.len(), 4);
        let text = g.put("| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(text.contains("|  | two<br>lines | w |  |"), "{text}");
        g.rows[2][3] = "=HYPERLINK(\"http://x\")".to_string();
        let tsv = g.tsv();
        assert!(tsv.contains("\"two\nlines\""), "{tsv}");
        assert!(
            tsv.contains("'=HYPERLINK"),
            "a formula is written as text: {tsv}"
        );
        assert_eq!(crate::node::parse_tsv(&tsv).len(), 3);
    }

    /// The order shown is only shown until it is kept; numbers sort by value.
    #[test]
    fn a_sort_is_shown_until_it_is_kept() {
        let mut g = tables_in(
            "| 메뉴 | 가격 |\n|---|---|\n| 라떼 | 4,500 |\n| 물 | 900 |\n| 콜드브루 | 12,000 |",
        )
        .remove(0);
        g.sort = Some((1, true));
        assert_eq!(g.order(), [0, 3, 1, 2], "the header stays first");
        assert_eq!(g.rows[1][0], "라떼", "the table itself is unchanged");
        g.keep_order();
        assert_eq!(g.rows[1][0], "콜드브루");
        assert_eq!(g.rows[3][0], "물");
        assert!(g.sort.is_none() && g.undo());
        assert_eq!(g.rows[1][0], "라떼");
    }

    /// A data node's whole output: CSV stays CSV, TSV stays TSV, and a JSON array keeps
    /// its field order, its numbers as numbers and its fence.
    #[test]
    fn whole_outputs_keep_their_format() {
        let mut csv = tables_in("이름,금액\n김,\"1,000\"\n이,200\n").remove(0);
        assert_eq!(csv.source, Source::Delimited(','));
        csv.rows[2][1] = "250".to_string();
        assert_eq!(
            csv.put("이름,금액\n김,\"1,000\"\n이,200\n"),
            "이름,금액\n김,\"1,000\"\n이,250\n"
        );
        let mut tsv = tables_in("a\tb\n1\t2").remove(0);
        tsv.rows[1][0] = "x".to_string();
        assert_eq!(tsv.put("a\tb\n1\t2"), "a\tb\nx\t2");
        let json = "```json\n[{\"name\": \"라떼\", \"price\": 4500, \"hot\": true, \"tags\": [\"a\"]}, {\"name\": \"물\", \"price\": null, \"hot\": false}]\n```";
        let mut g = tables_in(json).remove(0);
        assert_eq!(
            g.rows[0],
            ["name", "price", "hot", "tags"],
            "the fields keep their order"
        );
        assert_eq!(g.rows[1], ["라떼", "4500", "true", "[\"a\"]"]);
        g.rows[2][1] = "1000".to_string();
        g.rows[1][1] = "많음".to_string();
        let out = g.put(json);
        assert!(
            out.starts_with("```json\n[") && out.ends_with("]\n```"),
            "{out}"
        );
        let back: serde_json::Value =
            serde_json::from_str(out.trim_start_matches("```json").trim_end_matches("```"))
                .unwrap();
        assert_eq!(back[1]["price"], 1000, "a number column keeps numbers");
        assert_eq!(
            back[0]["price"], "많음",
            "words that are no number stay words"
        );
        assert_eq!(back[1]["hot"], false);
        assert_eq!(back[0]["tags"][0], "a");
        assert!(back[1]["tags"].is_null());
        // Prose with commas on one line is no table.
        assert!(tables_in("안녕하세요, 반갑습니다.").is_empty());
    }

    /// D1: the buttons put their marks on the lines selected and take them off again.
    #[test]
    fn format_buttons_mark_the_selected_lines() {
        let text = "첫 줄\n둘째 줄\n셋째 줄";
        let (out, sel) = put_mark(text, 2..6, Mark::Bullets, Lang::Ko);
        assert_eq!(out, "- 첫 줄\n- 둘째 줄\n셋째 줄");
        assert_eq!(sel, 0..12);
        let (out, _) = put_mark(&out, sel, Mark::Numbers, Lang::Ko);
        assert_eq!(
            out, "1. 첫 줄\n2. 둘째 줄\n셋째 줄",
            "numbers replace the bullets"
        );
        let (out, sel) = put_mark(&out, 0..3, Mark::Numbers, Lang::Ko);
        assert_eq!(out, "첫 줄\n2. 둘째 줄\n셋째 줄", "and come off again");
        let (out, _) = put_mark(&out, sel, Mark::Heading(2), Lang::Ko);
        assert_eq!(out, "## 첫 줄\n2. 둘째 줄\n셋째 줄");
        let (out, _) = put_mark(&out, 0..0, Mark::Heading(2), Lang::Ko);
        assert_eq!(out, "첫 줄\n2. 둘째 줄\n셋째 줄");
        let (out, sel) = put_mark("값은 중요합니다", 3..5, Mark::Bold, Lang::Ko);
        assert_eq!((out.as_str(), sel.clone()), ("값은 **중요**합니다", 5..7));
        assert_eq!(
            put_mark(&out, sel, Mark::Bold, Lang::Ko).0,
            "값은 중요합니다"
        );
        // The stars selected with the words come off too.
        assert_eq!(
            put_mark(&out, 3..9, Mark::Bold, Lang::Ko),
            ("값은 중요합니다".to_string(), 3..5)
        );
        // A selection ending at the start of a line leaves that line alone.
        let (out, _) = put_mark("a\nb\nc", 0..2, Mark::Bullets, Lang::Ko);
        assert_eq!(out, "- a\nb\nc");
        let (out, sel) = put_mark("글", 1..1, Mark::Table, Lang::Ko);
        assert!(
            out.starts_with("글\n\n| 열 1 | 열 2 | 열 3 |\n|---|---|---|\n"),
            "{out}"
        );
        assert_eq!(line_of(&out, sel.start), 2);
        assert_eq!(tables_in(&out).len(), 1);
        assert_eq!(put_mark("글", 0..0, Mark::Rule, Lang::Ko).0, "글\n\n---\n");
    }

    #[test]
    fn saved_files_are_found_in_any_language() {
        let out = "[저장됨] C:\\a\\보고.docx\n[Saved] C:\\a\\보고.xlsx\n[저장됨] C:\\a\\보고.txt";
        assert_eq!(saved_files(out).len(), 3);
        assert_eq!(readable_file(out).as_deref(), Some("C:\\a\\보고.xlsx"));
        assert_eq!(readable_file("그냥 글"), None);
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
    }

    /// R2: a workbook and a document the app wrote, changed and read back, come back as
    /// the text they were made from, the changes counted.
    #[test]
    fn saved_files_read_back_as_their_text() {
        let dir = std::env::temp_dir().join(format!("symphony-readback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let design = crate::reportdesign::Design::plain();
        for name in ["a.xlsx", "a.docx"] {
            let path = dir.join(name);
            let bytes = crate::filegen::render(Lang::Ko, &path, ANSWER, "제목", &design).unwrap();
            std::fs::write(&path, bytes).unwrap();
            let text = read_back(&path.display().to_string()).unwrap();
            let tables = tables_in(&text);
            assert_eq!(tables.len(), 2, "{name}: {text}");
            assert_eq!(tables[0].rows[2], ["콜드브루", "5,000"], "{name}: {text}");
            assert!(text.contains("뒤 글."), "{name}: {text}");
            assert_eq!(
                change_summary(Lang::Ko, ANSWER, &text),
                "바뀐 곳 없음",
                "{name}: {text}"
            );
            let changed = text.replacen("5,000", "5,500", 1).replacen("100", "130", 1);
            assert_eq!(change_summary(Lang::Ko, ANSWER, &changed), "칸 2개 바뀜");
        }
        assert_eq!(change_summary(Lang::Ko, "a\nb", "a\nc\nd"), "줄 2개 바뀜");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Applied, the corrected output goes on and the AI's answer stays as the previous
    /// output (a second correction keeps it); undo brings the answer back.
    #[test]
    fn applying_keeps_the_ai_answer_as_the_previous_output() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].output = ANSWER.to_string();
        app.open_edit(Target::Output(id));
        let w = app.edit_win.as_mut().unwrap();
        w.show_tab(Tab::Table);
        w.grid.as_mut().unwrap().rows[1][1] = "4,800".to_string();
        w.grid.as_mut().unwrap().dirty = true;
        app.apply_edit();
        assert!(app.edit_win.is_none());
        let node = &app.nodes[0];
        assert!(node.output.contains("| 라떼 | 4,800 |") && node.output_edited);
        assert_eq!(node.prev_output.as_deref(), Some(ANSWER));
        app.open_edit(Target::Output(id));
        app.edit_win.as_mut().unwrap().text.push_str("덧붙임\n");
        app.apply_edit();
        assert!(app.nodes[0].output.ends_with("덧붙임\n"));
        assert_eq!(
            app.nodes[0].prev_output.as_deref(),
            Some(ANSWER),
            "the AI's answer is kept"
        );
        // Unchanged, nothing is applied.
        app.open_edit(Target::Output(id));
        app.apply_edit();
        assert_eq!(app.status, "바뀐 것이 없습니다.");
        app.undo();
        app.undo();
        assert_eq!(app.nodes[0].output, ANSWER);
        // A run makes a new answer: the correction is the previous output then.
        let mut node = app.nodes[0].clone();
        node.output_edited = true;
        App::stash_output(&mut node);
        assert!(!node.output_edited);
    }

    /// "Run the nodes after": the corrected node is not run again, the node after it
    /// reads the corrected output.
    #[test]
    fn the_nodes_after_read_the_corrected_output() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.add_node("B".to_string(), "{{input}}".to_string(), true);
        let (a, b) = (app.nodes[0].id, app.nodes[1].id);
        app.nodes[1].mode = crate::node::NodeMode::Template;
        app.nodes[1].add_input(a);
        app.nodes[0].output = "AI 답".to_string();
        app.open_edit(Target::Output(a));
        app.edit_win.as_mut().unwrap().text = "고친 답".to_string();
        app.apply_edit();
        assert!(app.status.contains('1'), "{}", app.status);
        assert!(app.run_after(a));
        let start = std::time::Instant::now();
        while app.batch.is_active() {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(20),
                "batch hung"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.poll_jobs();
        }
        assert_eq!(app.nodes[1].output.trim(), "고친 답");
        assert_eq!(
            app.nodes[0].output, "고친 답",
            "the corrected node did not run"
        );
        assert!(!app.run_after(b), "nothing after the last node");
    }

    /// An approval's draft is corrected before it is approved, and the wait for it stops
    /// counting down while it is.
    #[test]
    fn an_approval_draft_is_corrected_in_the_window() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("승인".to_string(), String::new(), true);
        let id = app.nodes[0].id;
        let (tx, _rx) = std::sync::mpsc::channel();
        app.approvals
            .insert(id, (tx, "| a |\n|---|\n| 1 |".to_string(), Vec::new()));
        app.open_edit(Target::Draft(id));
        let w = app.edit_win.as_mut().unwrap();
        w.show_tab(Tab::Table);
        let g = w.grid.as_mut().unwrap();
        g.rows[1][0] = "2".to_string();
        g.dirty = true;
        app.apply_edit();
        assert_eq!(app.approvals[&id].1, "| a |\n|---|\n| 2 |");
        assert!(
            app.nodes[0].output.is_empty(),
            "the node's output is not touched"
        );
        // Gone before it was applied: the window closes itself.
        app.open_edit(Target::Draft(id));
        app.approvals.clear();
        crate::theme::test_pass(&ctx, input(vec![]), |ctx| {
            crate::theme::central(ctx, |ui| app.render_edit_window(ctx, ui));
        });
        assert!(app.edit_win.is_none());
    }

    fn fix_of(rx: mpsc::Receiver<JobResult>, sent: &str) -> AiFix {
        AiFix {
            rx,
            sent: sent.to_string(),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// R3: the AI's corrected text comes into the window (without a fence around it), and
    /// "undo" takes it back.
    #[test]
    fn an_ai_correction_comes_in_and_can_be_undone() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].output = "원래 글".to_string();
        app.open_edit(Target::Output(id));
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(JobResult::Text("```markdown\n고친 글\n```".to_string()))
            .unwrap();
        app.edit_win.as_mut().unwrap().ai = Some(fix_of(rx, "원래 글"));
        app.poll_edit_ai(&ctx);
        let w = app.edit_win.as_mut().unwrap();
        assert_eq!(w.text, "고친 글");
        assert!(w.undo_text());
        assert_eq!(w.text, "원래 글");
        let req = fix_request("본문", "표에 열을 더해");
        assert!(req.contains("본문") && req.contains("표에 열을 더해"));
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 760.0),
            )),
            events,
            ..Default::default()
        }
    }

    /// Each JSON value goes back as what it was: a renamed column's numbers stay numbers,
    /// `null` stays `null`, a field an object did not have is not added, and a column of
    /// words and numbers keeps both. Moves and undo carry what each cell held.
    #[test]
    fn json_cells_go_back_as_what_they_were() {
        let text = r#"[{"name":"라떼","price":4500,"memo":null,"code":"007"},{"name":"모카","price":5000,"code":8}]"#;
        let json = |g: &mut Grid| -> serde_json::Value {
            serde_json::from_str(&g.clone().put(text)).unwrap()
        };
        let was: serde_json::Value = serde_json::from_str(text).unwrap();
        let mut g = tables_in(text).remove(0);
        assert_eq!(json(&mut g), was, "untouched");
        let price = g.rows[0].iter().position(|k| k == "price").unwrap();
        let memo = g.rows[0].iter().position(|k| k == "memo").unwrap();
        g.rows[0][price] = "가격".to_string();
        let v = json(&mut g);
        assert_eq!(v[0]["가격"], 4500);
        assert_eq!(v[0]["memo"], serde_json::Value::Null);
        assert!(v[1].get("memo").is_none(), "{v}");
        assert_eq!((&v[0]["code"], &v[1]["code"]), (&"007".into(), &8.into()));
        // A new row's cells are as their columns; a missing field filled in is written.
        g.insert_row(1);
        g.rows[1][price] = "10".to_string();
        g.rows[3][memo] = "적음".to_string();
        let v = json(&mut g);
        assert_eq!(v[0]["가격"], 10);
        assert_eq!(v[1]["가격"], 4500);
        assert_eq!(v[2]["memo"], "적음");
        // Moved columns and rows take their kinds along, and undo puts them back.
        let mut g = tables_in(text).remove(0);
        let code = g.rows[0].iter().position(|k| k == "code").unwrap();
        g.move_col(code, true);
        g.move_row(1, false);
        let v = json(&mut g);
        assert_eq!(v[0]["code"], 8);
        assert_eq!(v[1]["code"], "007");
        assert!(g.undo() && g.undo());
        assert_eq!(json(&mut g), was);
        g.sort = Some((price, true));
        g.keep_order();
        let v = json(&mut g);
        assert_eq!((&v[0]["price"], &v[0]["code"]), (&5000.into(), &8.into()));
        g.delete_col(0);
        assert_eq!(json(&mut g)[1]["price"], 4500);
    }

    /// Typing in the sorted column leaves the row where it is, with the keyboard in it; a
    /// paste goes down the rows as they are shown. Sorted again, the row moves.
    #[test]
    fn a_sorted_table_stays_still_while_it_is_typed_in() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let id = app.nodes[0].id;
        let mut s = String::from("| 이름 | 값 |\n|---|---|\n");
        for i in 1..=300 {
            s.push_str(&format!("| n{i} | {} |\n", i * 10));
        }
        app.nodes[0].output = s;
        app.open_edit(Target::Output(id));
        let w = app.edit_win.as_mut().unwrap();
        w.show_tab(Tab::Table);
        w.grid.as_mut().unwrap().sort = Some((1, false));
        let pass = |app: &mut App, ev: Vec<egui::Event>| {
            crate::theme::test_pass(&ctx, input(ev), |ctx| {
                crate::theme::central(ctx, |ui| app.render_edit_window(ctx, ui));
            });
        };
        pass(&mut app, vec![]);
        pass(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(cell_id(2, 1)));
        pass(&mut app, vec![]);
        for _ in 0..3 {
            pass(&mut app, vec![egui::Event::Text("9".into())]);
            let g = app.edit_win.as_mut().unwrap().grid.as_mut().unwrap();
            assert_eq!(g.view().iter().position(|r| *r == 2), Some(2));
            assert_eq!(ctx.memory(|m| m.focused()), Some(cell_id(2, 1)));
        }
        let g = app.edit_win.as_mut().unwrap().grid.as_mut().unwrap();
        assert!(g.rows[2][1].contains("999"), "{}", g.rows[2][1]);
        assert_ne!(g.order()[2], 2, "the value alone would have moved it");
        g.apply(Op::Sort(1, false));
        assert_ne!(g.view()[2], 2, "sorted again");
        // A paste into the shown rows.
        let mut g = tables_in("| a | b |\n|---|---|\n| x | 3 |\n| y | 1 |\n| z | 2 |").remove(0);
        g.sort = Some((1, false));
        assert_eq!(*g.view(), [0, 2, 3, 1]);
        g.paste(2, 1, "10\n20\n30");
        assert_eq!(
            g.rows[1..]
                .iter()
                .map(|r| r[1].as_str())
                .collect::<Vec<_>>(),
            ["30", "10", "20"]
        );
        assert_eq!(*g.view(), [0, 2, 3, 1], "what was pasted stays in place");
    }

    /// The steps kept for undo hold a bounded number of cells: 200 copies of a big table
    /// took gigabytes.
    #[test]
    fn undo_of_a_big_table_is_bounded() {
        let rows: Vec<Vec<String>> = vec![vec![String::new(); 50]; 19_000];
        let mut g = Grid::new(rows, Vec::new(), Source::Delimited(','));
        for _ in 0..8 {
            g.insert_row(1);
        }
        let cells: usize = g.undo.iter().map(Undo::cells).sum();
        assert!(cells <= UNDO_CELLS && g.undo.len() >= 3, "{cells}");
        assert!(g.undo());
        assert_eq!(g.rows.len(), 19_007);
    }

    /// Reading a saved file back does not throw away another node's open correction.
    #[test]
    fn a_read_back_waits_for_the_open_correction() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        app.add_node("B".to_string(), "b".to_string(), true);
        let (a, b) = (app.nodes[0].id, app.nodes[1].id);
        app.nodes[0].output = "원래".to_string();
        let p = std::env::temp_dir().join(format!("symphony-back-{}.txt", std::process::id()));
        std::fs::write(&p, "파일 글").unwrap();
        app.nodes[1].output = format!("[저장됨] {}", p.display());
        app.open_edit(Target::Output(a));
        app.edit_win.as_mut().unwrap().text = "한 시간 고친 글".to_string();
        app.open_read_back(b);
        let w = app.edit_win.as_ref().unwrap();
        assert!(w.target == Target::Output(a) && w.text == "한 시간 고친 글");
        assert_eq!(app.status, "고치던 창을 먼저 적용하거나 닫으세요.");
        app.apply_edit();
        app.open_read_back(b);
        assert!(app.edit_win.as_ref().unwrap().text.starts_with("파일 글"));
        let _ = std::fs::remove_file(p);
    }

    /// A correction started before a new answer came asks before it takes that answer's
    /// place, and an output corrected by hand can be put back however often the node ran.
    #[test]
    fn a_new_answer_and_a_correction_do_not_wipe_each_other_out() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let a = app.nodes[0].id;
        let answer = |app: &mut App, text: &str| {
            App::stash_output(&mut app.nodes[0]);
            app.nodes[0].output = text.to_string();
        };
        app.nodes[0].output = "첫 답".to_string();
        app.open_edit(Target::Output(a));
        app.edit_win.as_mut().unwrap().text = "첫 답 고침".to_string();
        answer(&mut app, "새 답");
        app.apply_edit();
        assert_eq!(app.nodes[0].output, "새 답", "not written over yet");
        assert!(app.edit_win.as_ref().is_some_and(|w| w.stale));
        app.apply_edit();
        assert_eq!(app.nodes[0].output, "첫 답 고침");
        assert_eq!(app.nodes[0].prev_output.as_deref(), Some("새 답"));
        for text in ["둘째 답", "셋째 답"] {
            answer(&mut app, text);
        }
        assert_eq!(app.nodes[0].kept_edit.as_deref(), Some("첫 답 고침"));
        app.put_back_edit(a);
        let node = &app.nodes[0];
        assert_eq!(node.output, "첫 답 고침");
        assert_eq!(node.prev_output.as_deref(), Some("셋째 답"));
        assert!(node.output_edited && node.kept_edit.is_none());
        app.undo();
        assert_eq!(app.nodes[0].output, "셋째 답");
        // Kept in the file, not in a version's identity.
        let saved = serde_json::to_string(&app.nodes[0]).unwrap();
        assert!(saved.contains("kept_edit"), "{saved}");
    }

    /// The AI's correction: the demo model and one over the limit are not asked; an answer
    /// cut off is not put in; one that comes after more typing is offered; what it cost is
    /// on the node either way.
    #[test]
    fn an_ai_correction_never_takes_more_than_it_was_given() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let a = app.nodes[0].id;
        app.nodes[0].output = ANSWER.to_string();
        app.open_edit(Target::Output(a));
        app.edit_win.as_mut().unwrap().ask = "인상률 열을 추가해".to_string();
        app.spawn_edit_ai();
        let w = app.edit_win.as_ref().unwrap();
        assert!(w.ai.is_none() && w.note.contains("Mock"), "{}", w.note);
        app.config.provider = crate::store::Provider::Claude;
        app.config.model = "claude-opus-5-5".to_string();
        app.config.budget_usd = 0.000001;
        app.spawn_edit_ai();
        let w = app.edit_win.as_ref().unwrap();
        assert!(w.ai.is_none() && w.note.contains("상한"), "{}", w.note);

        let usage = |cut: u64| crate::llm::Usage {
            input: 1_000,
            output: 500,
            calls: 1,
            cut,
            ..Default::default()
        };
        let come = |app: &mut App, text: &str, cut: u64| {
            let (tx, rx) = mpsc::channel();
            tx.send(JobResult::Llm {
                text: text.to_string(),
                usage: Some(usage(cut)),
                model: "claude-opus-5-5".to_string(),
            })
            .unwrap();
            app.edit_win.as_mut().unwrap().ai = Some(fix_of(rx, ANSWER));
            app.poll_edit_ai(&ctx);
        };
        come(&mut app, "# 메뉴 검토\n\n앞", 1);
        assert_eq!(
            app.edit_win.as_ref().unwrap().text,
            ANSWER,
            "cut: not put in"
        );
        let node = &app.nodes[0];
        assert_eq!(node.last_usage.unwrap().input, 1_000);
        assert!(node.last_cost.unwrap() > 0.0 && !node.answer_cut());
        app.edit_win.as_mut().unwrap().text = "기다리는 동안 더 고침".to_string();
        come(&mut app, "AI가 고친 글", 0);
        let w = app.edit_win.as_ref().unwrap();
        assert_eq!(w.text, "기다리는 동안 더 고침");
        assert_eq!(w.offer.as_deref(), Some("AI가 고친 글"));
        assert_eq!(app.nodes[0].last_usage.unwrap().calls, 2);
        app.edit_win.as_mut().unwrap().text = ANSWER.to_string();
        come(&mut app, "AI가 고친 글", 0);
        assert_eq!(app.edit_win.as_ref().unwrap().text, "AI가 고친 글");
        // Closing the window stops the answer.
        let (_tx, rx) = mpsc::channel();
        let fix = fix_of(rx, ANSWER);
        let stop = Arc::clone(&fix.stop);
        app.edit_win.as_mut().unwrap().ai = Some(fix);
        app.edit_win = None;
        assert!(stop.load(Ordering::Relaxed));
    }

    /// The window draws both tabs without a panic, and Esc with changes asks first (Esc
    /// again goes back to them); with none, it closes.
    #[test]
    fn the_window_draws_and_asks_before_throwing_changes_away() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("A".to_string(), "a".to_string(), true);
        let id = app.nodes[0].id;
        app.nodes[0].output = ANSWER.to_string();
        app.open_edit(Target::Output(id));
        for tab in [Tab::Text, Tab::Table, Tab::Text] {
            app.edit_win.as_mut().unwrap().show_tab(tab);
            for _ in 0..2 {
                crate::theme::test_pass(&ctx, input(vec![]), |ctx| {
                    crate::theme::central(ctx, |ui| app.render_edit_window(ctx, ui));
                });
            }
        }
        assert!(
            !app.edit_win.as_ref().unwrap().changed(),
            "drawing changes nothing"
        );
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        app.edit_win.as_mut().unwrap().text.push('!');
        let press = |app: &mut App| {
            crate::theme::test_pass(&ctx, input(vec![esc.clone()]), |ctx| {
                app.edit_window_keys(ctx, false);
            });
        };
        press(&mut app);
        assert!(
            app.edit_win.as_ref().is_some_and(|w| w.discard),
            "asked first"
        );
        press(&mut app);
        assert!(
            app.edit_win.as_ref().is_some_and(|w| !w.discard),
            "back to the changes"
        );
        app.edit_win.as_mut().unwrap().text.pop();
        press(&mut app);
        assert!(app.edit_win.is_none(), "nothing changed: closed");
    }
}
