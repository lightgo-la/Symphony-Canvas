//! Notes (memos, texts, tables and pictures) picked along with cards, so that a part of the
//! canvas is moved, copied and deleted as one. One note on its own is `App::note_sel`.

use crate::i18n::t;
use crate::node::CanvasNote;
use crate::state::App;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Default)]
pub(crate) struct PickedNotes {
    ids: BTreeSet<usize>,
    /// The cards picked beside them: once others are, the notes are let go.
    beside: HashSet<usize>,
    /// A card was picked or let go with Shift since: that is no other pick.
    pub(crate) added: bool,
}

impl PickedNotes {
    pub(crate) fn has(&self, id: usize) -> bool {
        self.ids.contains(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
    }
}

impl App {
    /// Every note picked, with cards or on its own, in the canvas's order.
    pub(crate) fn notes_picked(&self) -> Vec<usize> {
        let picked = |id: &usize| self.picked.has(*id) || self.note_sel == Some(*id);
        self.notes.iter().map(|n| n.id).filter(picked).collect()
    }

    /// Picks `notes` along with the cards picked now. The only thing picked, a note is picked
    /// as a click does.
    pub(crate) fn pick_notes(&mut self, notes: impl IntoIterator<Item = usize>) {
        self.picked.ids.extend(self.note_sel);
        self.picked.ids.extend(notes);
        self.drop_note_sel();
        if self.selected.is_empty() && self.picked.ids.len() == 1 {
            if let Some(id) = self.picked.ids.pop_first() {
                self.select_note(id);
            }
            return;
        }
        self.note_cell = None;
        self.table_sel = None;
        self.picked.beside.clone_from(&self.selected);
    }

    /// Shift+click on a note: in with the rest, or out of it.
    pub(crate) fn toggle_note(&mut self, id: usize) {
        if self.note_sel == Some(id) {
            self.drop_note_sel();
        } else if !self.picked.ids.remove(&id) {
            self.pick_notes([id]);
        }
    }

    /// Lets the picked notes go once other cards are picked, without Shift, or a note or a
    /// cell is typed in. Run every frame.
    pub(crate) fn settle_picked_notes(&mut self) {
        let shift = std::mem::take(&mut self.picked.added);
        // A card picked with Shift while one note was: both are.
        if shift && self.note_sel.is_some() && !self.selected.is_empty() {
            self.pick_notes([]);
        }
        if self.picked.is_empty() {
            return;
        }
        let there: HashSet<usize> = self.notes.iter().map(|n| n.id).collect();
        self.picked.ids.retain(|id| there.contains(id));
        if self.selected != self.picked.beside {
            let on_canvas = |id: &usize| self.nodes.iter().any(|n| n.id == *id);
            // Cards deleted meanwhile are no change of what is picked.
            let same = self.selected.is_subset(&self.picked.beside)
                && !(self.picked.beside.difference(&self.selected)).any(on_canvas);
            if shift || same {
                self.picked.beside.clone_from(&self.selected);
            } else {
                self.picked.clear();
            }
        }
        if self.note_focus.is_some() || self.note_cell.is_some() || self.table_sel.is_some() {
            self.picked.clear();
        }
    }

    /// Lets every picked note go.
    pub(crate) fn drop_notes(&mut self) {
        self.drop_note_sel();
        self.picked.clear();
    }

    /// Moves all that is picked by `step` canvas units: a picked note was dragged.
    pub(crate) fn move_picked(&mut self, step: [f32; 2]) {
        let board = self.config.board_limit();
        let picked = |n: &&crate::node::PromptNode| self.selected.contains(&n.id);
        let common = crate::cards::common_step(
            step,
            self.nodes.iter().filter(picked).map(|n| {
                let wanted = [n.pos[0] + step[0], n.pos[1] + step[1]];
                let at = crate::node::clamp_board_step(n.pos, wanted, n.estimated_size(), board);
                [at[0] - n.pos[0], at[1] - n.pos[1]]
            }),
        );
        for n in self
            .nodes
            .iter_mut()
            .filter(|n| self.selected.contains(&n.id))
        {
            n.pos = [n.pos[0] + common[0], n.pos[1] + common[1]];
        }
        self.move_picked_notes(common);
    }

    /// Moves the picked notes by `step` canvas units.
    pub(crate) fn move_picked_notes(&mut self, step: [f32; 2]) {
        for n in self.notes.iter_mut().filter(|n| self.picked.has(n.id)) {
            n.pos = [n.pos[0] + step[0], n.pos[1] + step[1]];
        }
    }

    /// The notes inside group `gid`: they move with its frame, as its cards do.
    pub(crate) fn group_notes(&self, gid: usize) -> Vec<usize> {
        let Some(g) = self.groups.iter().find(|g| g.id == gid) else {
            return Vec::new();
        };
        let inside = self.notes.iter().filter(|n| g.contains(n.pos, n.size));
        inside.map(|n| n.id).collect()
    }

    /// Deletes the picked cards and notes in one undo step.
    pub(crate) fn delete_picked(&mut self, cards: &[usize], notes: &[usize]) {
        let lang = self.config.lang;
        let there = |id: &&usize| self.notes.iter().any(|n| n.id == **id);
        let notes: Vec<usize> = notes.iter().filter(there).copied().collect();
        let cards: Vec<usize> = (cards.iter())
            .filter(|id| self.nodes.iter().any(|n| n.id == **id))
            .copied()
            .collect();
        match (cards.is_empty(), notes.is_empty()) {
            (_, true) => return self.delete_nodes(&cards),
            (true, false) if notes.len() == 1 => return self.delete_note(notes[0]),
            (true, false) => self.push_undo(),
            // Its undo step holds the notes too.
            (false, false) => self.delete_nodes(&cards),
        }
        self.take_notes_off(&notes);
        self.status = t(lang, "노드 {n}개와 메모·표·그림 {m}개를 삭제했습니다.")
            .replace("{n}", &cards.len().to_string())
            .replace("{m}", &notes.len().to_string());
    }

    /// Copies of the picked cards and notes beside them, in one undo step.
    pub(crate) fn clone_picked(&mut self) {
        let lang = self.config.lang;
        let cards = self.selected_in_order();
        let notes = self.notes_picked();
        if notes.is_empty() {
            return self.clone_nodes(&cards);
        }
        if cards.is_empty() {
            self.push_undo();
        } else {
            self.clone_nodes(&cards);
        }
        for id in &notes {
            let Some(mut copy) = self.notes.iter().find(|n| n.id == *id).cloned() else {
                continue;
            };
            copy.id = self.new_note_id();
            copy.pos = [copy.pos[0] + 40.0, copy.pos[1] + 40.0];
            self.notes.push(copy);
        }
        self.mark_dirty();
        self.status = t(lang, "노드 {n}개와 메모·표·그림 {m}개를 복제했습니다.")
            .replace("{n}", &cards.len().to_string())
            .replace("{m}", &notes.len().to_string());
    }

    /// The picked notes for the clipboard: as they are, for a paste into this app, and as
    /// they may leave this PC.
    pub(crate) fn notes_to_copy(&self) -> (Vec<CanvasNote>, Vec<CanvasNote>) {
        let picked: HashSet<usize> = self.notes_picked().into_iter().collect();
        let mut own: Vec<CanvasNote> = (self.notes.iter())
            .filter(|n| picked.contains(&n.id))
            .cloned()
            .collect();
        for n in &mut own {
            n.rest = Default::default();
        }
        let mut sent = own.clone();
        for n in &mut sent {
            // The app's own pictures go by name; the rest are files of this PC.
            if let Some(path) = &mut n.image {
                let name = Some(&*path).filter(|p| crate::media::is_own_media(p));
                *path = name
                    .and_then(|p| crate::media::file_name(p))
                    .unwrap_or_default();
            }
            n.text = crate::store::without_home(&n.text);
            for cell in n.table.iter_mut().flat_map(|t| &mut t.rows).flatten() {
                *cell = crate::store::without_home(cell);
            }
        }
        (own, sent)
    }

    /// Puts copied notes on the canvas, moved by `shift`; their new numbers by the old.
    pub(crate) fn paste_notes(
        &mut self,
        notes: Vec<CanvasNote>,
        shift: [f32; 2],
        foreign: bool,
    ) -> HashMap<usize, usize> {
        let mut map = HashMap::new();
        for mut n in notes {
            if let Some(path) = &mut n.image {
                if !path.is_empty() && !path.contains(['/', '\\', ':']) {
                    *path = crate::media::own_media_named(path).display().to_string();
                }
                // As on import: no file of this PC that someone else's text names.
                if foreign && !crate::media::is_own_media(path) {
                    path.clear();
                }
            }
            let id = self.new_note_id();
            map.entry(n.id).or_insert(id);
            n.id = id;
            n.pos = [n.pos[0] + shift[0], n.pos[1] + shift[1]];
            let mut one = [n];
            crate::node::clean_note_images(&mut one);
            crate::node::clean_note_tables(&mut one);
            self.notes.extend(one);
        }
        map
    }

    /// Cells copied from a spreadsheet as a table on the canvas; false for any other text.
    pub(crate) fn paste_cells(&mut self, text: &str, at: Option<[f32; 2]>) -> bool {
        let Some(rows) = spreadsheet_cells(text) else {
            return false;
        };
        let (r, c) = (rows.len(), rows[0].len());
        let lang = self.config.lang;
        if self.add_table_from_rows(rows, at, "").is_none() {
            return false;
        }
        self.status = t(lang, "붙여 넣은 칸으로 표를 만들었습니다: {r}행 × {c}열")
            .replace("{r}", &r.to_string())
            .replace("{c}", &c.to_string());
        true
    }
}

/// The cells of `text`, when it is a range copied from a spreadsheet: every row has as many
/// cells as the first, two at least. Code and lists indented with tabs are none.
fn spreadsheet_cells(text: &str) -> Option<Vec<Vec<String>>> {
    let text = text.trim_end_matches(['\r', '\n']);
    if !text.contains('\t') {
        return None;
    }
    let rows = crate::node::parse_tsv(text);
    let cols = rows.first()?.len();
    let whole = cols >= 2 && rows.iter().all(|r| r.len() == cols);
    // Lines that all begin with a tab are words set in, not a column with nothing in it.
    let set_in = rows.iter().all(|r| r[0].trim().is_empty());
    let filled = rows.iter().flatten().filter(|c| !c.trim().is_empty());
    (whole && !set_in && filled.count() >= 2).then_some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_of_a_spreadsheet_are_told_from_words() {
        let cells = |text: &str| spreadsheet_cells(text).map(|r| (r.len(), r[0].len()));
        assert_eq!(cells("이름\t값\r\n가\t1\r\n나\t2\r\n"), Some((3, 2)));
        // The corner of a table is often empty, and so is the last cell.
        assert_eq!(cells("\t1월\t2월\n매출\t3\t\n"), Some((2, 3)));
        assert_eq!(cells("하나\t둘"), Some((1, 2)));
        // A cell with a line break in it.
        assert_eq!(cells("a\t\"b\nc\"\nd\te"), Some((2, 2)));
        assert_eq!(cells("fn main() {\n\tlet a = 1;\n}"), None);
        assert_eq!(cells("\t한 줄\n\t두 줄"), None);
        assert_eq!(cells("그냥 글"), None);
        assert_eq!(cells("\t\n\t"), None);
        assert_eq!(cells("a\tb\nc"), None);
    }
}
