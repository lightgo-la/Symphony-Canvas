//! How a canvas table is held: its rows, and the table itself, are shared until changed.
//!
//! A table has no limit on its rows, columns or words. Held as plain vectors, every frame,
//! undo step and autosave copied all of its cells: 100,000 rows of 26 cost a third of a
//! second each time. Shared, a copy is a counter, and a change copies the one row it is in.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Weak};

use crate::node::{CellMerge, NoteTable};

/// A row of cells. Used as the vector it is; copies share it until one of them is changed.
#[derive(Clone, Default)]
pub struct TableRow(Arc<Vec<String>>);

impl TableRow {
    /// A row of `cols` empty cells.
    pub fn empty(cols: usize) -> TableRow {
        TableRow(Arc::new(vec![String::new(); cols]))
    }

    /// Whether both are one row in memory (equal without looking at the cells).
    pub fn is_same(&self, other: &TableRow) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Where it is in memory, to tell rows apart by.
    pub fn place(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl Deref for TableRow {
    type Target = Vec<String>;
    fn deref(&self) -> &Vec<String> {
        &self.0
    }
}

impl DerefMut for TableRow {
    fn deref_mut(&mut self) -> &mut Vec<String> {
        Arc::make_mut(&mut self.0)
    }
}

impl std::fmt::Debug for TableRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<Vec<String>> for TableRow {
    fn from(cells: Vec<String>) -> TableRow {
        TableRow(Arc::new(cells))
    }
}

impl<'a> IntoIterator for &'a TableRow {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut TableRow {
    type Item = &'a mut String;
    type IntoIter = std::slice::IterMut<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.deref_mut().iter_mut()
    }
}

impl PartialEq for TableRow {
    fn eq(&self, other: &TableRow) -> bool {
        self.is_same(other) || self.0 == other.0
    }
}

impl<T> PartialEq<Vec<T>> for TableRow
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &Vec<T>) -> bool {
        *self.0 == *other
    }
}

impl<T, const N: usize> PartialEq<[T; N]> for TableRow
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &[T; N]) -> bool {
        *self.0 == *other
    }
}

impl serde::Serialize for TableRow {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for TableRow {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<String>::deserialize(d).map(TableRow::from)
    }
}

/// A note's table. Used as the table it is; copies (a frame's, an undo step's, a save's)
/// share it until one of them is changed.
#[derive(Clone, Default)]
pub struct SharedTable(Arc<NoteTable>);

impl SharedTable {
    /// What tells this table, as it is now, from every later state of it: a change gives the
    /// table a new place in memory, and the mark keeps the old one from being used again.
    pub fn mark(&self) -> Weak<NoteTable> {
        Arc::downgrade(&self.0)
    }

    /// Whether the table is as it was when `mark` was made.
    pub fn is_marked(&self, mark: &Weak<NoteTable>) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.0), mark.as_ptr())
    }

    /// Whether both are one table in memory.
    pub fn is_same(&self, other: &SharedTable) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for SharedTable {
    type Target = NoteTable;
    fn deref(&self) -> &NoteTable {
        &self.0
    }
}

impl DerefMut for SharedTable {
    fn deref_mut(&mut self) -> &mut NoteTable {
        Arc::make_mut(&mut self.0)
    }
}

impl std::fmt::Debug for SharedTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<NoteTable> for SharedTable {
    fn from(table: NoteTable) -> SharedTable {
        SharedTable(Arc::new(table))
    }
}

impl PartialEq for SharedTable {
    fn eq(&self, other: &SharedTable) -> bool {
        self.is_same(other) || self.0 == other.0
    }
}

impl serde::Serialize for SharedTable {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for SharedTable {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        NoteTable::deserialize(d).map(SharedTable::from)
    }
}

/// A table's joined cells by row, to ask about many cells: looked for one by one, a table
/// with a joined cell in each of its rows took the square of them.
#[derive(Default)]
pub struct MergeMap {
    by_row: Vec<Vec<CellMerge>>,
}

impl MergeMap {
    /// Those of `merges` that are inside `rows` rows and `cols` columns, join two cells or
    /// more and lie over none before them; the map of them, and them.
    pub fn of(merges: &[CellMerge], rows: usize, cols: usize) -> (MergeMap, Vec<CellMerge>) {
        let mut map = MergeMap::default();
        let mut kept = Vec::with_capacity(merges.len());
        for m in merges {
            let inside = m.rows >= 1
                && m.cols >= 1
                && (m.rows > 1 || m.cols > 1)
                && m.r.checked_add(m.rows).is_some_and(|end| end <= rows)
                && m.c.checked_add(m.cols).is_some_and(|end| end <= cols);
            if !inside {
                continue;
            }
            if map.by_row.is_empty() {
                map.by_row = vec![Vec::new(); rows];
            }
            let span = m.r..m.r + m.rows;
            let over = |k: &CellMerge| k.c < m.c + m.cols && m.c < k.c + k.cols;
            if map.by_row[span.clone()].iter().flatten().any(over) {
                continue;
            }
            for row in &mut map.by_row[span] {
                row.push(*m);
            }
            kept.push(*m);
        }
        (map, kept)
    }

    /// The joined cells cell (`r`, `c`) is part of.
    pub fn at(&self, r: usize, c: usize) -> Option<CellMerge> {
        let row = self.by_row.get(r)?;
        row.iter().copied().find(|m| m.contains(r, c))
    }

    /// A cell hidden under joined cells (not their top left).
    pub fn covered(&self, r: usize, c: usize) -> bool {
        self.at(r, c).is_some_and(|m| (m.r, m.c) != (r, c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy costs nothing until it is changed, a change reaches no other copy, and only the
    /// row changed is copied.
    #[test]
    fn a_change_copies_only_the_row_it_is_in() {
        let mut table = SharedTable::from(NoteTable::new(3, 1_000));
        table.rows[5][1] = "a".into();
        let step = table.clone();
        assert!(step.is_same(&table));
        let mark = table.mark();
        assert!(table.is_marked(&mark));
        table.rows[7][2] = "b".into();
        assert!(!table.is_marked(&mark), "a change is seen");
        assert_eq!(step.rows[7][2], "");
        assert_eq!(table.rows[7][2], "b");
        let copied = (0..1_000)
            .filter(|&r| !table.rows[r].is_same(&step.rows[r]))
            .count();
        assert_eq!(copied, 1);
        assert_ne!(step, table);
        table.rows[7][2].clear();
        assert_eq!(step, table, "equal by what is in them");
    }

    /// With no copy left, a change still is one: what was worked out from the table before
    /// it is not taken for the table's now.
    #[test]
    fn a_change_in_place_is_seen_too() {
        let mut table = SharedTable::from(NoteTable::new(1, 1));
        let mark = table.mark();
        table.rows[0][0].push('x');
        assert!(!table.is_marked(&mark));
        let now = table.mark();
        assert!(table.is_marked(&now));
    }

    /// The file is as it was before rows were shared.
    #[test]
    fn a_shared_table_is_saved_as_plain_rows() {
        let mut table = SharedTable::from(NoteTable::new(2, 2));
        table.rows[0][1] = "값".into();
        let json = serde_json::to_string(&table).unwrap();
        assert!(json.contains(r#""rows":[["","값"],["",""]]"#), "{json}");
        let back: SharedTable = serde_json::from_str(&json).unwrap();
        assert_eq!(back, table);
    }

    #[test]
    fn joined_cells_are_found_by_row() {
        let m = |r, c, rows, cols| CellMerge { r, c, rows, cols };
        let all = [
            m(0, 0, 2, 2),
            m(1, 1, 1, 2), // over the first
            m(1, 2, 3, 1),
            m(3, 0, 1, 1),          // one cell
            m(3, 1, 2, 1),          // past the last row
            m(usize::MAX, 0, 2, 1), // no such row
        ];
        let (map, kept) = MergeMap::of(&all, 4, 3);
        assert_eq!(kept, [m(0, 0, 2, 2), m(1, 2, 3, 1)]);
        assert_eq!(map.at(1, 1), Some(m(0, 0, 2, 2)));
        assert_eq!(map.at(2, 2), Some(m(1, 2, 3, 1)));
        assert_eq!(map.at(0, 2), None);
        assert!(map.covered(1, 0) && !map.covered(0, 0) && !map.covered(9, 9));
    }
}
