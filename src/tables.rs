//! Table notes (12-20): rows and columns put in, taken out and moved, cells picked, joined,
//! coloured, emptied, sorted and filtered, a worked-out row under them, and tables to and
//! from files, cards and AI answers. Drawing and the cell being typed in are in `cards`.
use crate::i18n::t;
use crate::node::{
    CanvasNote, CellAlign, NOTE_HEAD, NOTE_MIN, NOTE_TEXT_SIZE, NoteTable, SharedTable,
    TABLE_COL_MIN, TABLE_PAD, TableFilter, TableTotal,
};
use crate::state::{App, TableOp, TableSel};

/// The height a table note's cells share (canvas units): the note's, less its header strip
/// and margins.
pub(crate) fn cells_h(n: &CanvasNote) -> f32 {
    (n.size[1] - NOTE_HEAD - 1.5 * TABLE_PAD).max(1.0)
}

/// The rows' part of it: all of it, or with a total row all but one average row.
pub(crate) fn data_h(n: &CanvasNote) -> f32 {
    let (rows, total) = n
        .table
        .as_ref()
        .map_or((1, false), |t| (t.rows.len().max(1), t.total.is_some()));
    cells_h(n) * rows as f32 / (rows + usize::from(total)) as f32
}

/// Makes the note as high as rows `data` high need (and its total row, if any, one average
/// row more).
pub(crate) fn set_data_h(n: &mut CanvasNote, data: f32) {
    let (rows, total) = n
        .table
        .as_ref()
        .map_or((1, false), |t| (t.rows.len().max(1), t.total.is_some()));
    let cells = data * (rows + usize::from(total)) as f32 / rows as f32;
    n.size[1] = (NOTE_HEAD + 1.5 * TABLE_PAD + cells).max(NOTE_MIN[1]);
}

/// The width a table's cells share: the note's, less its margins.
pub(crate) fn inner_w(width: f32) -> f32 {
    (width - 2.0 * TABLE_PAD).max(1.0)
}

/// The size of the words in a table note's cells (canvas units).
pub(crate) fn text_px(n: &CanvasNote) -> f32 {
    n.style.clean_size().unwrap_or(NOTE_TEXT_SIZE)
}

/// The least size of a table note: room for every column, and every row at least one line
/// of its words high (the shortest row too, whatever the others' share).
pub(crate) fn least_size(n: &CanvasNote) -> [f32; 2] {
    let Some(t) = n.table.as_ref().filter(|_| n.image.is_none()) else {
        return NOTE_MIN;
    };
    let row_min = crate::node::table_row_min(text_px(n));
    let rows = t.rows.len().max(1) as f32;
    // A row a file makes next to nothing does not blow the table up. The floor goes with the
    // rows there are: of 5,000, each one's equal share is less than a thousandth.
    let floor = (0.01 / rows).min(1e-3);
    let shortest = t
        .row_shares()
        .into_iter()
        .fold(1.0_f32, f32::min)
        .max(floor);
    let data = (row_min / shortest).max(rows * row_min);
    let cells = data * (rows + f32::from(u8::from(t.total.is_some()))) / rows;
    [
        (t.cols() as f32 * TABLE_COL_MIN + 2.0 * TABLE_PAD).max(NOTE_MIN[0]),
        (NOTE_HEAD + cells + 1.5 * TABLE_PAD).max(NOTE_MIN[1]),
    ]
}

/// How a table goes to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableFile {
    Csv,
    Xlsx,
}

impl App {
    fn table_note(&self, id: usize) -> Option<&CanvasNote> {
        self.notes.iter().find(|n| n.id == id && n.is_table())
    }

    /// Table `id`, shared with the canvas until one of them is changed.
    pub(crate) fn table_of(&self, id: usize) -> Option<SharedTable> {
        self.table_note(id).and_then(|n| n.table.clone())
    }

    /// Changes table `id` as one undo step.
    fn edit_table<R>(&mut self, id: usize, f: impl FnOnce(&mut SharedTable) -> R) -> Option<R> {
        self.table_note(id)?;
        self.push_undo();
        let n = self.notes.iter_mut().find(|n| n.id == id)?;
        let out = f(n.table.as_mut()?);
        self.mark_dirty();
        Some(out)
    }

    /// Adds or takes out a row or column of a table note, by cell `at` (row, column). The
    /// note grows or shrinks by that row or column, so the others keep their size.
    pub(crate) fn table_op(&mut self, id: usize, at: [usize; 2], op: TableOp) {
        self.table_op_n(id, at, op, 1);
    }

    /// The same for `count` rows or columns from cell `at` (the rows or columns of the
    /// cells picked). Rows are counted as shown: a filter's hidden ones are not taken out.
    pub(crate) fn table_op_n(&mut self, id: usize, at: [usize; 2], op: TableOp, count: usize) {
        let Some(n) = self.table_note(id) else {
            return;
        };
        let tb = n.table.as_ref().expect("a table note");
        let (rows, cols) = (tb.rows.len(), tb.cols());
        // The last row and the last column stay.
        if op == TableOp::DelRow && rows <= 1 || op == TableOp::DelCol && cols <= 1 {
            return;
        }
        let count = count.max(1);
        let (r, c) = (at[0].min(rows - 1), at[1].min(cols - 1));
        // A row the filter hides is not the one meant, nor the shown one after it: nothing
        // is taken out, and there is nothing to undo (12-23, u4).
        if op == TableOp::DelRow && !tb.shown_rows().contains(&r) {
            return;
        }
        let data = data_h(n);
        let row_shares = tb.row_shares();
        let col_shares = tb.shares();
        self.push_undo();
        let n = self
            .notes
            .iter_mut()
            .find(|n| n.id == id)
            .expect("found above");
        let width = n.size[0];
        let tb = n.table.as_mut().expect("a table note");
        let mut done = count;
        let mut taken: Vec<usize> = Vec::new();
        let mut new_data = data;
        match op {
            TableOp::RowAbove | TableOp::RowBelow => {
                let to = if op == TableOp::RowAbove { r } else { r + 1 };
                tb.insert_rows(to, count);
                // Shown like the rows beside them: empty ones went out of sight at once.
                if let Some(f) = tb.filter.clone() {
                    for row in &mut tb.rows[to..to + count] {
                        row[f.col] = f.new_value();
                    }
                }
                new_data += count as f32 * data / rows as f32;
            }
            TableOp::ColLeft | TableOp::ColRight => {
                let to = if op == TableOp::ColLeft { c } else { c + 1 };
                tb.insert_cols(to, count);
                // The new columns as wide as an equal share, the others as wide as they were.
                n.size[0] = inner_w(width) * (cols + done) as f32 / cols as f32 + 2.0 * TABLE_PAD;
            }
            TableOp::DelRow => {
                let gone: Vec<usize> = tb
                    .shown_rows()
                    .into_iter()
                    .filter(|x| *x >= r)
                    .take(count.min(rows - 1))
                    .collect();
                done = gone.len();
                new_data -= gone.iter().map(|x| row_shares[*x]).sum::<f32>() * data;
                tb.remove_rows(&gone);
                taken = gone;
            }
            TableOp::DelCol => {
                done = count.min(cols - 1).min(cols - c);
                let gone: f32 = col_shares[c..c + done].iter().sum();
                tb.remove_cols(c, done);
                n.size[0] = (inner_w(width) * (1.0 - gone) + 2.0 * TABLE_PAD).max(NOTE_MIN[0]);
            }
        }
        let (rows, cols) = (tb.rows.len(), tb.cols());
        if matches!(op, TableOp::RowAbove | TableOp::RowBelow | TableOp::DelRow) {
            set_data_h(n, new_data.max(1.0));
        }
        // The cell being typed in stays on its words, or the nearest cell.
        if let Some((cid, cr, cc)) = self.note_cell
            && cid == id
        {
            let cr = match op {
                TableOp::RowAbove if cr >= r => cr + done,
                TableOp::DelRow => cr - taken.iter().filter(|x| **x < cr).count(),
                _ => cr,
            };
            let cc = match op {
                TableOp::ColLeft if cc >= c => cc + done,
                TableOp::DelCol if cc >= c + done => cc - done,
                TableOp::DelCol if cc >= c => c,
                _ => cc,
            };
            self.note_cell = Some((id, cr.min(rows - 1), cc.min(cols - 1)));
            self.note_cell_focus = true;
        }
        if self.table_sel.is_some_and(|s| s.id == id) {
            self.table_sel = None;
        }
        self.mark_dirty();
    }

    /// Moves the row (`rows`) or column of cell `at` one place on (`forward`: down or right)
    /// or back, its words, size and colours with it.
    pub(crate) fn table_move(&mut self, id: usize, at: [usize; 2], rows: bool, forward: bool) {
        let lang = self.config.lang;
        let Some(mut moved) = self.table_of(id) else {
            return;
        };
        // Past the rows a filter hides, to the next one shown.
        let mut steps = 1;
        let ok = if rows {
            let shown = moved.shown_rows();
            let next = if forward {
                shown.iter().copied().find(|x| *x > at[0])
            } else {
                shown.iter().copied().rev().find(|x| *x < at[0])
            };
            steps = next.map_or(0, |x| x.abs_diff(at[0]));
            steps > 0
                && (0..steps).all(|k| {
                    let r = if forward { at[0] + k } else { at[0] - k };
                    moved.move_row(r, forward)
                })
        } else {
            moved.move_col(at[1], forward)
        };
        if !ok {
            let (i, len) = (at[1], moved.cols());
            let at_edge = if rows {
                steps == 0
            } else if forward {
                i + 1 >= len
            } else {
                i == 0
            };
            if !at_edge {
                self.status = t(lang, "합친 칸이 걸쳐 있어 옮길 수 없습니다.").to_string();
            }
            return;
        }
        self.edit_table(id, |t| *t = moved);
        let step = |x: usize| if forward { x + steps } else { x - steps };
        if let Some((cid, r, c)) = self.note_cell
            && cid == id
        {
            self.note_cell = Some(if rows && r == at[0] {
                (id, step(r), c)
            } else if !rows && c == at[1] {
                (id, r, step(c))
            } else {
                (id, r, c)
            });
            self.note_cell_focus = true;
        }
        if self.table_sel.is_some_and(|s| s.id == id) {
            let to = if rows {
                [step(at[0]), at[1]]
            } else {
                [at[0], step(at[1])]
            };
            self.table_sel = Some(TableSel { id, a: to, b: to });
        }
    }

    /// Puts text copied from a spreadsheet into a table note from cell (`r`, `c`), the table
    /// growing to take it. The note grows with its new rows and columns. Pasted on several
    /// cells picked, one cell's words fill them all, as a spreadsheet does.
    pub(crate) fn paste_into_table(&mut self, id: usize, r: usize, c: usize, text: &str) {
        let lang = self.config.lang;
        let mut cells = crate::node::parse_tsv(text);
        let Some(n) = self.table_note(id) else {
            return;
        };
        if cells.is_empty() {
            return;
        }
        // One cell's words into joined cells: they are one cell, and stay so. Spread over the
        // cells they are made of, the words came apart into as many copies.
        let one = matches!(cells.as_slice(), [row] if row.len() == 1);
        if one {
            let tb = n.table.as_ref().expect("a table note");
            let picked = (self.table_sel)
                .filter(|s| s.id == id)
                .map(|s| tb.span(s.a, s.b))
                .filter(|p| (p[0], p[1]) == (r, c));
            let range = picked.unwrap_or_else(|| tb.span([r, c], [r, c]));
            let joined = tb
                .merges
                .iter()
                .any(|m| crate::node::ranges_meet(m.range(), range));
            if joined {
                self.paste_one(id, range, &cells[0][0]);
                return;
            }
            let [r0, c0, r1, c1] = range;
            if r1 > r0 || c1 > c0 {
                let one = cells[0][0].clone();
                let rows = tb.shown_in(range).len().max(1);
                cells = vec![vec![one; c1 - c0 + 1]; rows];
            }
        }
        let data = data_h(n);
        let rows_before = n.table.as_ref().map_or(1, |t| t.rows.len().max(1));
        self.push_undo();
        let n = self
            .notes
            .iter_mut()
            .find(|n| n.id == id)
            .expect("found above");
        let tb = n.table.as_mut().expect("a table note");
        let cols = tb.cols();
        tb.paste(r, c, &cells);
        let (new_rows, new_cols) = (tb.rows.len(), tb.cols());
        if new_cols > cols {
            // The new columns as wide as an equal share, the others as wide as they were.
            n.size[0] = inner_w(n.size[0]) * new_cols as f32 / cols.max(1) as f32 + 2.0 * TABLE_PAD;
        }
        set_data_h(
            n,
            data + (new_rows - rows_before) as f32 * data / rows_before as f32,
        );
        let (h, w) = (cells.len(), cells.iter().map(Vec::len).max().unwrap_or(0));
        self.status = t(lang, "붙여 넣었습니다: {r}행 × {c}열")
            .replace("{r}", &h.to_string())
            .replace("{c}", &w.to_string());
        // A pasted cell of several lines needs its row higher.
        self.table_fit.push(id);
        self.mark_dirty();
    }

    /// `words` into each cell of `range` that is shown, joined cells as one.
    fn paste_one(&mut self, id: usize, range: [usize; 4], words: &str) {
        let lang = self.config.lang;
        let words = crate::node::clean_cell(words);
        let put = self.edit_table(id, |t| {
            let joined = t.merge_map();
            let mut put = 0;
            for r in t.shown_in(range) {
                for c in range[1]..=range[3] {
                    if !joined.covered(r, c)
                        && let Some(cell) = t.rows.get_mut(r).and_then(|row| row.get_mut(c))
                    {
                        cell.clone_from(&words);
                        put += 1;
                    }
                }
            }
            put
        });
        let n = put.unwrap_or(0);
        self.status = t(lang, "붙여 넣었습니다: {r}행 × {c}열")
            .replace(
                "{r}",
                &if n > 1 { range[2] - range[0] + 1 } else { 1 }.to_string(),
            )
            .replace(
                "{c}",
                &if n > 1 { range[3] - range[1] + 1 } else { 1 }.to_string(),
            );
        self.table_fit.push(id);
    }

    /// Pans just as far as cell (`r`, `c`) of table `id` needs to be in sight: the keys went
    /// on to rows under the window's edge, and what was typed there was not seen.
    pub(crate) fn follow_cell(&mut self, id: usize, [r, c]: [usize; 2]) {
        // In the lens the table is drawn over the canvas: panning does not move it.
        let Some(view) = self.central_rect.filter(|_| self.note_lens != Some(id)) else {
            return;
        };
        let Some(n) = self.table_note(id) else {
            return;
        };
        let tb = n.table.as_ref().expect("a table note");
        let (z, note) = self.note_on_screen(n);
        let share = |shares: &[f32], of: &mut dyn Iterator<Item = usize>| -> f32 {
            let part: f64 = of
                .map(|i| f64::from(shares.get(i).copied().unwrap_or(0.0)))
                .sum();
            part as f32
        };
        let (rows, cols) = (tb.row_shares(), tb.shares());
        let over = tb.shown_rows().into_iter().take_while(|x| *x < r);
        let (high, wide) = (data_h(n) * z, inner_w(n.size[0]) * z);
        let y0 = note.max.y - (TABLE_PAD + cells_h(n)) * z + share(&rows, &mut { over }) * high;
        let x0 = note.min.x + TABLE_PAD * z + share(&cols, &mut (0..c)) * wide;
        let (y1, x1) = (
            y0 + share(&rows, &mut std::iter::once(r)) * high,
            x0 + share(&cols, &mut std::iter::once(c)) * wide,
        );
        // Its start wins where the whole of it does not fit.
        let by = |from: f32, to: f32, low: f32, high: f32| {
            let edge = 24.0_f32.min((high - low) / 4.0);
            let back = (high - edge - to).min(0.0);
            back + (low + edge - (from + back)).max(0.0)
        };
        self.canvas[0] += by(x0, x1, view[0], view[2]);
        self.canvas[1] += by(y0, y1, view[1], view[3]);
    }

    /// Empties the cells of `range`.
    pub(crate) fn table_clear(&mut self, id: usize, range: [usize; 4]) {
        let lang = self.config.lang;
        let Some(tb) = self.table_of(id) else {
            return;
        };
        let filled = tb
            .shown_in(range)
            .into_iter()
            .flat_map(|r| tb.rows[r].iter().take(range[3] + 1).skip(range[1]))
            .filter(|c| !c.is_empty())
            .count();
        if filled == 0 {
            return;
        }
        let n = self.edit_table(id, |t| t.clear(range)).unwrap_or(0);
        self.status = t(lang, "칸 {n}개를 비웠습니다.").replace("{n}", &n.to_string());
    }

    /// Gives the cells of `range` a colour, or takes it away.
    pub(crate) fn table_fill(&mut self, id: usize, range: [usize; 4], rgb: Option<[u8; 3]>) {
        self.edit_table(id, |t| t.set_fill(range, rgb));
    }

    /// Joins the cells of `range`.
    pub(crate) fn table_merge(&mut self, id: usize, range: [usize; 4]) {
        let lang = self.config.lang;
        let Some(mut joined) = self.table_of(id) else {
            return;
        };
        if joined.filter.is_some() {
            self.status = t(lang, "거르기를 해제한 뒤 칸을 합칠 수 있습니다.").to_string();
            return;
        }
        if !joined.merge(range) {
            self.status = t(lang, "다른 합친 칸과 겹쳐 합칠 수 없습니다.").to_string();
            return;
        }
        self.edit_table(id, |t| *t = joined);
        let n = (range[2] - range[0] + 1) * (range[3] - range[1] + 1);
        self.status = t(lang, "칸 {n}개를 합쳤습니다.").replace("{n}", &n.to_string());
        self.after_joining(id, range);
    }

    /// Joins the cells of `range` row by row, one joined cell in each.
    pub(crate) fn table_merge_rows(&mut self, id: usize, range: [usize; 4]) {
        let lang = self.config.lang;
        let Some(mut joined) = self.table_of(id) else {
            return;
        };
        if joined.filter.is_some() {
            self.status = t(lang, "거르기를 해제한 뒤 칸을 합칠 수 있습니다.").to_string();
            return;
        }
        if !joined.merge_rows(range) {
            self.status = t(lang, "다른 합친 칸과 겹쳐 합칠 수 없습니다.").to_string();
            return;
        }
        self.edit_table(id, |t| *t = joined);
        let n = (range[2] - range[0] + 1) * (range[3] - range[1] + 1);
        self.status = t(lang, "칸 {n}개를 합쳤습니다.").replace("{n}", &n.to_string());
        self.after_joining(id, range);
    }

    /// The cells joined stay picked: what is done to them next (their alignment, a colour)
    /// needs no new pick.
    fn after_joining(&mut self, id: usize, range: [usize; 4]) {
        self.pick_range(id, range);
        self.table_fit.push(id);
    }

    /// Picks the cells of `range`, nothing typed in.
    pub(crate) fn pick_range(&mut self, id: usize, range: [usize; 4]) {
        self.table_sel = Some(TableSel {
            id,
            a: [range[0], range[1]],
            b: [range[2], range[3]],
        });
        if self.note_cell.is_some_and(|(cid, ..)| cid == id) {
            self.note_cell = None;
        }
    }

    /// Splits the joined cells in `range`.
    pub(crate) fn table_unmerge(&mut self, id: usize, range: [usize; 4]) {
        if self.table_of(id).is_some_and(|mut t| t.unmerge(range) > 0) {
            self.edit_table(id, |t| t.unmerge(range));
        }
    }

    /// Sets the alignment of columns `c0..=c1`.
    pub(crate) fn table_align(&mut self, id: usize, cols: [usize; 2], align: CellAlign) {
        self.edit_table(id, |t| {
            for c in cols[0]..=cols[1] {
                t.set_col_align(c, align);
            }
        });
    }

    /// Sets where the words of the cells of `range` sit; nothing to undo if they do already.
    pub(crate) fn table_side(&mut self, id: usize, range: [usize; 4], align: CellAlign) {
        let Some(now) = self.table_of(id) else {
            return;
        };
        let mut next = now.clone();
        next.set_side(range, align);
        if next.sides != now.sides || next.aligns != now.aligns {
            self.edit_table(id, |t| *t = next);
        }
    }

    /// The cells what is done to table `id` as a whole is about, and the first of them: those
    /// picked, else the one typed in, else none.
    pub(crate) fn table_worked_in(&self, id: usize) -> Option<([usize; 4], [usize; 2])> {
        let typed = self.note_cell.filter(|c| c.0 == id);
        let (a, b) = self
            .table_sel
            .filter(|s| s.id == id)
            .map(|s| (s.a, s.b))
            .or(typed.map(|(_, r, c)| ([r, c], [r, c])))?;
        // Asked of every table in every frame: looked up only for the one worked in.
        Some((self.table_of(id)?.span(a, b), a))
    }

    /// A column's name for a message: its header cell, or its letter.
    fn column_name(t: &NoteTable, c: usize) -> String {
        let head = t
            .rows
            .first()
            .and_then(|r| r.get(c))
            .map(|s| s.lines().next().unwrap_or_default().trim().to_string())
            .filter(|s| t.header && !s.is_empty());
        head.unwrap_or_else(|| crate::filegen::column_name(c))
    }

    /// Puts the rows in order of column `col`.
    pub(crate) fn table_sort(&mut self, id: usize, col: usize, desc: bool) {
        let lang = self.config.lang;
        let Some(mut sorted) = self.table_of(id) else {
            return;
        };
        if !sorted.sort(col, desc) {
            self.status = t(lang, "합친 칸이 있는 행은 정렬할 수 없습니다.").to_string();
            return;
        }
        let name = Self::column_name(&sorted, col);
        self.edit_table(id, |t| *t = sorted);
        if self.note_cell.is_some_and(|(cid, ..)| cid == id) {
            self.note_cell = None;
        }
        self.table_sel = None;
        self.status = t(
            lang,
            if desc {
                "«{name}» 열의 큰 값부터 정렬했습니다. Ctrl+Z로 되돌립니다."
            } else {
                "«{name}» 열의 작은 값부터 정렬했습니다. Ctrl+Z로 되돌립니다."
            },
        )
        .replace("{name}", &name);
    }

    /// Shows only the rows whose cell in column `col` is `value`. A view, not an edit: not
    /// an undo step, and not saved.
    pub(crate) fn table_filter(&mut self, id: usize, col: usize, value: String) {
        let lang = self.config.lang;
        let Some(hidden) = self.keep_values(id, col, [value.clone()].into()) else {
            return;
        };
        let shown = if value.is_empty() {
            t(lang, "(빈 칸)").to_string()
        } else {
            value
        };
        self.status = t(
            lang,
            "«{value}»인 행만 보입니다 ({n}행 숨김). 표 메뉴의 «거르기 해제»로 모두 봅니다.",
        )
        .replace("{value}", &shown)
        .replace("{n}", &hidden.to_string());
    }

    /// Shows the rows of one more value of column `col`, or of one less: ticked in a list, of
    /// which all are on without a filter.
    pub(crate) fn table_filter_tick(&mut self, id: usize, col: usize, value: &str) {
        let Some(tb) = self.table_of(id) else {
            return;
        };
        let (all, _) = tb.column_values(col, usize::MAX);
        let kept = tb.filter.as_ref().filter(|f| f.col == col);
        let mut on = match kept {
            Some(f) => f.values.clone(),
            None => all.iter().map(|v| v.to_string()).collect(),
        };
        if !on.remove(value) {
            on.insert(value.to_string());
        }
        if all.iter().all(|v| on.contains(*v)) {
            self.table_filter_all(id, col, true);
        } else {
            self.keep_picked(id, col, on);
        }
    }

    /// Ticks every value of column `col`, or none.
    pub(crate) fn table_filter_all(&mut self, id: usize, col: usize, on: bool) {
        if on {
            self.table_unfilter(id);
            self.status = t(self.config.lang, "모든 행을 보입니다.").to_string();
        } else {
            self.keep_picked(id, col, Default::default());
        }
    }

    fn keep_picked(&mut self, id: usize, col: usize, on: std::collections::BTreeSet<String>) {
        let k = on.len();
        if let Some(hidden) = self.keep_values(id, col, on) {
            self.status = t(
                self.config.lang,
                "고른 값 {k}개의 행만 보입니다 ({n}행 숨김). 표 메뉴의 «거르기 해제»로 모두 봅니다.",
            )
            .replace("{k}", &k.to_string())
            .replace("{n}", &hidden.to_string());
        }
    }

    /// Filters a table by the values of a column; how many rows that hides.
    fn keep_values(
        &mut self,
        id: usize,
        col: usize,
        values: std::collections::BTreeSet<String>,
    ) -> Option<usize> {
        let lang = self.config.lang;
        if self.table_of(id)?.joins_rows() {
            self.status = t(lang, "여러 행을 합친 칸이 있으면 거를 수 없습니다.").to_string();
            return None;
        }
        let n = self.notes.iter_mut().find(|n| n.id == id)?;
        let tb = n.table.as_mut()?;
        tb.filter = Some(TableFilter {
            col,
            values,
            typed: None,
        });
        let hidden = tb.rows.len() - tb.shown_rows().len();
        if let Some((_, r, _)) = self.note_cell.filter(|(cid, ..)| *cid == id)
            && !tb.shown_rows().contains(&r)
        {
            self.note_cell = None;
        }
        self.table_sel = None;
        Some(hidden)
    }

    /// Shows every row again.
    pub(crate) fn table_unfilter(&mut self, id: usize) {
        if let Some(t) = self
            .notes
            .iter_mut()
            .find(|n| n.id == id)
            .and_then(|n| n.table.as_mut())
        {
            t.filter = None;
        }
    }

    /// Turns the header row on or off.
    pub(crate) fn table_header(&mut self, id: usize) {
        self.edit_table(id, |t| t.header = !t.header);
    }

    /// Words go on to the next line in their cells, or stop at the cell's edge.
    pub(crate) fn table_wrap(&mut self, id: usize) {
        self.edit_table(id, |t| t.wrap = !t.wrap);
        self.table_fit.push(id);
    }

    /// Puts a worked-out row under the cells, or takes it away. The rows keep their size:
    /// the note grows or shrinks by the row.
    pub(crate) fn table_total(&mut self, id: usize, total: Option<TableTotal>) {
        let Some(n) = self.table_note(id) else {
            return;
        };
        if n.table.as_ref().is_some_and(|t| t.total == total) {
            return;
        }
        let data = data_h(n);
        self.push_undo();
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            if let Some(t) = n.table.as_mut() {
                t.total = total;
            }
            set_data_h(n, data);
        }
        self.mark_dirty();
    }

    /// Every column as wide as the others, the table as wide as it was.
    pub(crate) fn table_equal_widths(&mut self, id: usize) {
        if self.table_of(id).is_some_and(|t| !t.widths.is_empty()) {
            self.edit_table(id, |t| t.widths.clear());
        }
    }

    /// The table as a Markdown table in a new card's prompt, beside the table.
    pub(crate) fn table_to_node(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(n) = self.table_note(id) else {
            return;
        };
        let tb = n.table.as_ref().expect("a table note");
        let at = [n.pos[0] + n.size[0] + 40.0, n.pos[1]];
        let title = tb
            .rows
            .first()
            .filter(|_| tb.header)
            .and_then(|r| r.iter().find(|c| !c.trim().is_empty()))
            .map(|c| {
                format!(
                    "{} — {}",
                    t(lang, "표"),
                    c.lines().next().unwrap_or_default()
                )
            })
            .unwrap_or_else(|| t(lang, "표").to_string());
        let prompt = format!(
            "{}\n\n{}",
            t(lang, "다음 표를 바탕으로 답하세요."),
            tb.with_total(lang).to_markdown()
        );
        self.add_prompt_node(title, prompt);
        let Some(card) = self.nodes.last_mut() else {
            return;
        };
        card.pos = at;
        let card_id = card.id;
        self.selected.clear();
        self.selected.insert(card_id);
        self.reveal(at);
        self.status = t(
            lang,
            "표를 새 노드의 프롬프트로 넣었습니다. 지시를 덧붙여 실행하세요.",
        )
        .to_string();
    }

    /// The table as a Markdown table at the end of card `card`'s prompt.
    pub(crate) fn table_into_prompt(&mut self, id: usize, card: usize) {
        let lang = self.config.lang;
        let whole = self.table_of(id).map(|t| t.with_total(lang).to_markdown());
        let Some(md) = whole else {
            return;
        };
        if !self.nodes.iter().any(|n| n.id == card) {
            return;
        }
        self.push_undo();
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == card) else {
            return;
        };
        let sep = if node.prompt.trim().is_empty() {
            ""
        } else {
            "\n\n"
        };
        node.prompt = format!("{}{sep}{md}", node.prompt.trim_end());
        let title = node.title.clone();
        self.mark_dirty();
        self.status =
            t(lang, "표를 «{title}» 노드의 프롬프트 끝에 붙였습니다.").replace("{title}", &title);
    }

    /// A table note of these cells (a file's, an AI answer's): its top left at `at`, else
    /// in the middle of the view. Its rows and columns are fitted to the words once drawn.
    pub(crate) fn add_table_from_rows(
        &mut self,
        rows: Vec<Vec<String>>,
        at: Option<[f32; 2]>,
        name: &str,
    ) -> Option<usize> {
        let lang = self.config.lang;
        if rows.iter().flatten().all(|c| c.trim().is_empty()) {
            self.status = t(lang, "표로 만들 칸이 없습니다.").to_string();
            return None;
        }
        let table = NoteTable::from_rows(rows);
        let (cols, n_rows) = (table.cols(), table.rows.len());
        let id = self.add_table_note(at, cols, n_rows);
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.table = Some(table.into());
        }
        self.note_cell = None;
        self.note_cell_focus = false;
        self.table_fit_cols.push(id);
        self.table_fit.push(id);
        self.status = t(lang, "표를 가져왔습니다: {name} ({r}행 × {c}열)")
            .replace("{name}", name)
            .replace("{r}", &n_rows.to_string())
            .replace("{c}", &cols.to_string());
        Some(id)
    }

    /// A table note from a CSV, TSV or Excel file; its id.
    pub(crate) fn import_table_file(
        &mut self,
        path: &std::path::Path,
        at: Option<[f32; 2]>,
    ) -> Option<usize> {
        let lang = self.config.lang;
        let name = crate::attach::file_name(&path.to_string_lossy());
        match read_table_file(path) {
            Ok(read) => {
                let id = self.add_table_from_rows(read.rows, at, &name);
                if let Some(table) = id
                    .filter(|_| !read.merges.is_empty())
                    .and_then(|id| self.notes.iter_mut().find(|n| n.id == id))
                    .and_then(|n| n.table.as_mut())
                {
                    table.join_cells(read.merges);
                }
                if read.tables > 1 && id.is_some() {
                    let note = t(lang, "파일에 표가 {n}개 있어 첫 표를 가져왔습니다.")
                        .replace("{n}", &read.tables.to_string());
                    self.status = format!("{} {note}", self.status);
                }
                if read.cut && id.is_some() {
                    let note = crate::attach::table_cut_notice(lang);
                    self.status = format!("⚠ {} {note}", self.status);
                }
                id
            }
            Err(e) => {
                self.status = t(lang, "표를 가져오지 못했습니다: {e}")
                    .replace("{e}", &crate::i18n::translated(lang, &e));
                None
            }
        }
    }

    /// Writes table `id` to `path` as a CSV or an Excel file, by `kind`.
    pub(crate) fn save_table_file(&mut self, id: usize, kind: TableFile, path: &std::path::Path) {
        let lang = self.config.lang;
        let Some(table) = self.table_of(id) else {
            return;
        };
        // The app's tables have no limit, a sheet of Excel does: more was left out unsaid.
        let (rows, cols) = crate::filegen::SHEET_MAX;
        if kind == TableFile::Xlsx && (table.rows.len() > rows || table.cols() > cols) {
            self.status = t(
                lang,
                "엑셀 시트는 {r}행 × {c}열까지라 이 표를 담을 수 없습니다. CSV로 저장하세요.",
            )
            .replace("{r}", &rows.to_string())
            .replace("{c}", &cols.to_string());
            return;
        }
        let cut = kind == TableFile::Xlsx
            && table
                .rows
                .iter()
                .flatten()
                // Counted only when it can be: three bytes a letter at the least of them.
                .any(|c| {
                    c.len() > crate::filegen::CELL_UNITS
                        && c.encode_utf16().count() > crate::filegen::CELL_UNITS
                });
        let table = table.with_total(lang);
        let bytes = match kind {
            TableFile::Csv => Ok(table.to_csv().into_bytes()),
            TableFile::Xlsx => crate::filegen::xlsx_of_table(lang, &table, &self.file_design()),
        };
        let name = crate::attach::file_name(&path.to_string_lossy());
        let saved =
            bytes.and_then(|b| crate::store::replace_file(path, &b).map_err(|e| e.to_string()));
        self.status = match saved {
            Ok(()) => {
                let done = t(lang, "표를 파일로 저장했습니다: {name}").replace("{name}", &name);
                if cut {
                    let more = t(
                        lang,
                        "엑셀 칸 하나에는 {n}자까지 들어가 넘는 글은 잘랐습니다. CSV에는 모두 들어갑니다.",
                    );
                    let n = crate::filegen::CELL_UNITS.to_string();
                    format!("{done} {}", more.replace("{n}", &n))
                } else {
                    done
                }
            }
            Err(e) => t(lang, "표를 저장하지 못했습니다: {e}").replace("{e}", &e),
        };
    }

    /// The first table in card `card`'s answer, as a table note beside the card.
    pub(crate) fn table_from_output(&mut self, card: usize) {
        let lang = self.config.lang;
        let Some(node) = self.nodes.iter().find(|n| n.id == card) else {
            return;
        };
        let Some(rows) = crate::filegen::first_table(&node.output) else {
            self.status = t(lang, "이 노드의 출력에 표가 없습니다.").to_string();
            return;
        };
        let [w, _] = node.canvas_size(self.zoom);
        let at = [node.pos[0] + w + 40.0, node.pos[1]];
        let title = node.title.clone();
        if self.add_table_from_rows(rows, Some(at), &title).is_some() {
            self.reveal(at);
        }
    }

    /// Keys on the cells picked in a table (no cell typed in): Ctrl+C copies them as a
    /// spreadsheet range, Ctrl+X too and empties them, Ctrl+V pastes from their top left
    /// (one cell copied fills them all), Delete empties them, the arrows move the pick
    /// (Shift: grow it), Ctrl+A picks every cell, Enter or F2 types in the first, Esc lets
    /// them go, and a letter typed replaces the first cell's words, as in a spreadsheet.
    /// Run before the canvas's own clipboard and keys: what it takes, they do not see.
    pub(crate) fn table_range_keys(&mut self, ctx: &egui::Context) {
        let Some(sel) = self.table_sel else {
            return;
        };
        let Some(tb) = self.table_of(sel.id) else {
            self.table_sel = None;
            return;
        };
        if crate::app::text_focused(ctx)
            || self.modal_open()
            || self.keys.capture.is_some()
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        let lang = self.config.lang;
        let id = sel.id;
        // The input method stays on while cells are picked: with it off, the first key of a
        // Korean word came as a Latin letter and took the cell's words with it.
        if let Some(n) = self.table_note(id) {
            let at = egui::pos2(
                n.pos[0] * self.zoom + self.canvas[0],
                n.pos[1] * self.zoom + self.canvas[1],
            );
            let rect = egui::Rect::from_min_size(at, egui::vec2(1.0, 20.0));
            ctx.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: rect,
                    should_interrupt_composition: false,
                });
            });
        }
        let (rows, cols) = (tb.rows.len(), tb.cols());
        if rows == 0 || cols == 0 {
            self.table_sel = None;
            return;
        }
        let range = tb.span(sel.a, sel.b);
        let shown = tb.shown_rows();
        let picked = tb.shown_in(range);
        // A filter can hide every row picked, and every row there is.
        let Some(&first) = picked.first() else {
            self.table_sel = None;
            return;
        };
        let take = |want: &dyn Fn(&egui::Event) -> bool| {
            ctx.input_mut(|i| {
                let at = i.events.iter().position(want);
                at.map(|at| i.events.remove(at))
            })
        };
        let key = |k: egui::Key, shift: Option<bool>, cmd: bool| {
            move |e: &egui::Event| {
                matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                    if *key == k
                        && shift.is_none_or(|s| modifiers.shift == s)
                        && modifiers.command == cmd
                        && !modifiers.alt)
            }
        };
        // Alt with a letter or digit is one of the app's shortcuts, which some keyboards
        // also send as a letter: it replaced the first cell's words (12-22, L7). AltGr
        // (Ctrl+Alt) types signs such as `@` and `€`.
        let shortcut = ctx.input(|i| i.modifiers.alt && !i.modifiers.ctrl);
        // A word begun with the input method: its first part is given again, whole, with the
        // next key or as it ends, to the cell's box, which is open by then.
        let begun = take(&|e| {
            matches!(e, egui::Event::Ime(egui::ImeEvent::Preedit { text, .. })
                if !text.is_empty() && !matches!(text.as_str(), "\n" | "\r"))
        });
        let ended = take(&|e| {
            matches!(e, egui::Event::Ime(egui::ImeEvent::Commit(text))
                if !text.is_empty() && !matches!(text.as_str(), "\n" | "\r"))
        });
        let composed = match (begun, ended) {
            (_, Some(egui::Event::Ime(egui::ImeEvent::Commit(text)))) => Some(text),
            (Some(_), _) => Some(String::new()),
            _ => None,
        };
        if take(&|e| matches!(e, egui::Event::Copy)).is_some() {
            ctx.copy_text(tb.range_tsv(range));
            let n = picked.len() * (range[3] - range[1] + 1);
            self.status = t(
                lang,
                "칸 {n}개를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다.",
            )
            .replace("{n}", &n.to_string());
        } else if take(&|e| matches!(e, egui::Event::Cut)).is_some() {
            ctx.copy_text(tb.range_tsv(range));
            self.table_clear(id, range);
        } else if let Some(egui::Event::Paste(text)) = take(&|e| matches!(e, egui::Event::Paste(_)))
        {
            self.paste_into_table(id, first, range[1], &text);
        } else if take(&key(egui::Key::Delete, None, false)).is_some()
            || take(&key(egui::Key::Backspace, None, false)).is_some()
        {
            self.table_clear(id, range);
        } else if take(&key(egui::Key::Escape, None, false)).is_some() {
            // From the cells to the table itself: Delete twice then takes it out.
            self.select_note(id);
        } else if take(&key(egui::Key::A, Some(false), true)).is_some() {
            self.table_sel = Some(crate::state::TableSel {
                id,
                a: [0, 0],
                b: [rows - 1, cols - 1],
            });
        } else if take(&key(egui::Key::Enter, Some(false), false)).is_some()
            || take(&key(egui::Key::F2, None, false)).is_some()
        {
            self.table_sel = None;
            let at = tb.anchor(first, range[1]);
            self.pick_cell(ctx, id, at);
        } else if let Some(typed) = composed.or_else(|| {
            let typed = (!shortcut).then(|| {
                take(&|e| matches!(e, egui::Event::Text(s) if !s.chars().any(char::is_control)))
            });
            match typed.flatten() {
                Some(egui::Event::Text(typed)) => Some(typed),
                _ => None,
            }
        }) {
            // As in a spreadsheet: the first cell's words become what is typed.
            let [r, c] = tb.anchor(first, range[1]);
            self.push_undo();
            if let Some(cell) = self
                .notes
                .iter_mut()
                .find(|n| n.id == id)
                .and_then(|n| n.table.as_mut())
                .and_then(|t| t.rows.get_mut(r))
                .and_then(|row| row.get_mut(c))
            {
                *cell = crate::node::clean_cell(&typed);
            }
            self.mark_dirty();
            self.table_sel = None;
            self.pick_cell(ctx, id, [r, c]);
            // Further letters typed go on in the cell, a step with these.
            self.table_typed = true;
        } else {
            for (k, dr, dc) in [
                (egui::Key::ArrowUp, -1, 0),
                (egui::Key::ArrowDown, 1, 0),
                (egui::Key::ArrowLeft, 0, -1),
                (egui::Key::ArrowRight, 0, 1),
            ] {
                let Some(egui::Event::Key { modifiers, .. }) = take(&key(k, None, false)) else {
                    continue;
                };
                let from = sel.b;
                // `shown` is not empty: it holds the rows picked.
                let row_at = shown.iter().position(|&x| x == from[0]).unwrap_or(0);
                let row = shown[(row_at as isize + dr).clamp(0, shown.len() as isize - 1) as usize];
                let col = (from[1] as isize + dc).clamp(0, cols as isize - 1) as usize;
                let to = [row, col];
                self.table_sel = Some(crate::state::TableSel {
                    id,
                    a: if modifiers.shift { sel.a } else { to },
                    b: to,
                });
                self.follow_cell(id, to);
                break;
            }
        }
    }

    /// Pans so cell (`r`, `c`) of table `id` is on screen, a filter that hides it taken off,
    /// and types in it.
    pub(crate) fn reveal_cell(&mut self, id: usize, r: usize, c: usize) {
        let Some(n) = self.table_note(id) else {
            return;
        };
        let tb = n.table.as_ref().expect("a table note");
        let hidden = !tb.shown_rows().contains(&r);
        let part = |shares: Vec<f32>, to: usize| -> f32 {
            let shares = shares.iter().take(to).map(|s| f64::from(*s));
            shares.sum::<f64>() as f32
        };
        let top = part(tb.row_shares(), r) * data_h(n);
        // A table wider than the window is panned sideways too: the cell was off to the right.
        let left = part(tb.shares(), c) * inner_w(n.size[0]);
        let near = left < crate::node::TILE_W;
        let pos = [n.pos[0] + if near { 0.0 } else { left }, n.pos[1] + top];
        let [ar, ac] = tb.anchor(r, c);
        if hidden {
            self.table_unfilter(id);
        }
        self.reveal(pos);
        self.table_sel = None;
        self.note_cell = Some((id, ar, ac));
        self.note_cell_focus = true;
    }
}

/// A file read for a table note.
pub(crate) struct TableRead {
    pub(crate) rows: Vec<Vec<String>>,
    /// How many tables the file has: these are the first one's rows.
    pub(crate) tables: usize,
    /// The joined cells of an Excel sheet, as rows and columns of `rows`.
    pub(crate) merges: Vec<[usize; 4]>,
    /// The file was too large: only its beginning was read.
    pub(crate) cut: bool,
}

/// The cells of a CSV, TSV or Excel file (its first sheet); of several tables, the first's.
/// Read as one table, the blank rows and the second header came along as rows of the first
/// (12-24, B3).
pub(crate) fn read_table_file(path: &std::path::Path) -> Result<TableRead, String> {
    let shown = path.to_string_lossy().to_string();
    let lower = shown.to_lowercase();
    let limit = crate::attach::max_bytes(&shown);
    let bytes = crate::attach::read_capped(path, limit)?;
    if lower.ends_with(".xlsx") {
        // The first sheet, its numbers as Excel shows them and its cells' line breaks kept.
        let sheet = crate::attach::excel_table(&bytes)?;
        let (rows, tables, picked) = first_of(sheet.rows);
        let merges = (sheet.merges.into_iter())
            .filter_map(|[r0, c0, r1, c1]| {
                let from = picked.iter().position(|r| *r == r0)?;
                let to = picked.iter().rposition(|r| *r <= r1)?;
                (to >= from).then_some([from, c0, to, c1])
            })
            .collect();
        return Ok(TableRead {
            rows,
            tables: tables + sheet.others,
            merges,
            cut: sheet.cut,
        });
    }
    let text = crate::attach::decode(&bytes)?;
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let delim = if lower.ends_with(".tsv") || first.contains('\t') {
        '\t'
    } else if first.matches(';').count() > first.matches(',').count() {
        ';'
    } else {
        ','
    };
    let mut rows = crate::node::parse_delimited(text, delim);
    while rows
        .last()
        .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
    {
        rows.pop();
    }
    let (rows, tables, _) = first_of(rows);
    Ok(TableRead {
        rows,
        tables,
        merges: Vec::new(),
        cut: false,
    })
}

/// The first table of a sheet's rows, how many there are, and which rows it is.
fn first_of(rows: Vec<Vec<String>>) -> (Vec<Vec<String>>, usize, Vec<usize>) {
    let mut tables = crate::dataprof::tables_of(&rows);
    // A line by itself is a title or a note, no table: beside one table the file comes as it
    // is. Taken for the first table, a title was all that came (12-24).
    tables.retain(|t| t.len() > 1);
    if let [first, _, ..] = tables.as_slice() {
        let wide = first
            .iter()
            .filter_map(|&r| rows[r].iter().rposition(|c| !c.trim().is_empty()))
            .max()
            .map_or(1, |i| i + 1);
        let picked = first
            .iter()
            .map(|&r| rows[r].iter().take(wide).cloned().collect())
            .collect();
        return (picked, tables.len(), first.clone());
    }
    let every = (0..rows.len()).collect();
    (rows, 1, every)
}

#[cfg(test)]
mod tests {
    /// 12-24: a CSV that starts with a title and a blank row comes whole, not as its title;
    /// of two tables under a title the first comes, and how many there are is told.
    #[test]
    fn a_title_line_is_not_the_first_table() {
        let dir = crate::store::TestDir::new("pc_title_csv");
        let path = dir.path().join("a.csv");
        let read = |text: &str| {
            std::fs::write(&path, text).unwrap();
            let read = super::read_table_file(&path).unwrap();
            (read.rows, read.tables)
        };
        let (rows, tables) = read("2026년 매출 보고서\n\n월,매출,비용\n1월,100,50\n2월,120,60\n");
        assert_eq!(tables, 1);
        assert_eq!(rows[0][0], "2026년 매출 보고서");
        assert_eq!(rows.last().unwrap(), &["2월", "120", "60"]);
        let (rows, tables) = read("보고서\n\n월,매출\n1월,100\n\n\n지역,점포,직원\n서울,3,9\n");
        assert_eq!(tables, 2);
        assert_eq!(rows, [["월", "매출"], ["1월", "100"]]);
    }
}
