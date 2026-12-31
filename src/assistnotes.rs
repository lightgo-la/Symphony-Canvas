//! The memos and tables of the canvas in the assistant's talk: it is told what they hold,
//! writes new ones, changes those that are there and links them to the nodes that read them.

use crate::assist::{Did, Mark, Reply, Sent};
use crate::blueprint::{index_of, indices_of, text_of};
use crate::i18n::t;
use crate::node::CanvasNote;
use crate::state::App;
use serde_json::Value;

/// A memo or a table as an answer writes it. `id` 0: a new one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NoteSaid {
    pub(crate) id: usize,
    pub(crate) text: String,
    pub(crate) rows: Vec<Vec<String>>,
    /// The nodes that are to read it.
    pub(crate) read_by: Vec<usize>,
}

/// How much of the notes goes with a message, and of one of them.
const ALL_CHARS: usize = 16_000;
const ONE_CHARS: usize = 4_000;
/// Of one that is selected: the message is most likely about it.
const PICKED_CHARS: usize = 12_000;
/// The most an answer makes.
const MOST: usize = 12;
const MOST_ROWS: usize = 500;
const MOST_COLS: usize = 50;

/// What the instructions say of the field.
pub(crate) const MEANING: &str = "- notes: memos and tables that lie on the canvas beside the nodes, for what the person \
     keeps and changes by hand: new ones (id 0) or some of those listed as notes (their id, \
     which is no node's). text: the whole text of a memo, else \"\". rows: all rows of a table, \
     each a list of its cells, the headings first, else []. They take the place of all that was \
     there; both empty leave it as it is. read_by: ids of the nodes that are to read it when \
     they run, else []. What an AI is to write at every run is a node, not a note.";

pub(crate) const EXAMPLE: &str = "- \"Put these prices in a table: americano 4500, latte 5000\": no nodes; notes id 0, text \
     \"\", rows [[\"Drink\",\"Price\"],[\"Americano\",\"4500\"],[\"Latte\",\"5000\"]], read_by [].";

/// The list's items in the answer's schema.
pub(crate) fn item_fields() -> Value {
    let text = serde_json::json!({"type": "string"});
    let row = serde_json::json!({"type": "array", "items": text});
    serde_json::json!({
        "id": {"type": "integer"},
        "read_by": {"type": "array", "items": {"type": "integer"}},
        "rows": {"type": "array", "items": row},
        "text": text
    })
}

/// One item of the list. None: nothing in it, as models fill in what they do not need.
pub(crate) fn read(v: &Value) -> Option<NoteSaid> {
    let rows = v.get("rows").and_then(Value::as_array);
    let row = |r: &Value| -> Vec<String> {
        let cells = r.as_array().map(Vec::as_slice).unwrap_or_default();
        cells.iter().map(|c| text_of(Some(c))).collect()
    };
    let said = NoteSaid {
        id: v.get("id").and_then(index_of).unwrap_or_default(),
        text: text_of(v.get("text")),
        rows: rows.into_iter().flatten().map(row).collect(),
        read_by: indices_of(v.get("read_by"), &mut 0),
    };
    let blank = said.rows.iter().flatten().all(|c| c.trim().is_empty());
    let empty = said.text.trim().is_empty() && blank;
    (!empty || said.id > 0 && !said.read_by.is_empty()).then_some(said)
}

/// What a note holds now, as one number.
fn mark(n: &CanvasNote) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::hash::DefaultHasher::new();
    n.text.hash(&mut h);
    if let Some(t) = &n.table {
        for row in &t.rows {
            row.len().hash(&mut h);
            row.iter().for_each(|c| c.hash(&mut h));
        }
    }
    h.finish()
}

/// A change of a note that holds, and how the person is told.
pub(crate) struct NoteChange {
    said: NoteSaid,
    pub(crate) did: Option<Did>,
}

impl App {
    /// The memos and tables, those selected first: what they hold goes with the message, as
    /// the nodes' texts do. Empty when there are none.
    pub(crate) fn assist_notes(&self, secrets: &[String], sent: &mut Sent) -> String {
        let share = if sent.local { 2 } else { 1 };
        let picked = |n: &CanvasNote| self.note_sel == Some(n.id) || self.picked.has(n.id);
        let mut notes: Vec<&CanvasNote> = self.notes.iter().filter(|n| !n.is_image()).collect();
        notes.sort_by_key(|n| !picked(n));
        let mut out = String::new();
        let (mut used, mut left_out) = (0, 0);
        for n in notes {
            let (kind, words) = match n.table.as_ref().filter(|_| n.is_table()) {
                Some(t) => {
                    let of = format!("table, {} rows x {} columns", t.rows.len(), t.cols());
                    (of, std::borrow::Cow::Owned(t.to_tsv()))
                }
                None => ("memo".to_string(), std::borrow::Cow::Borrowed(&*n.text)),
            };
            if words.trim().is_empty() && !picked(n) {
                continue;
            }
            let most = if picked(n) { PICKED_CHARS } else { ONE_CHARS };
            let left = (ALL_CHARS / share).saturating_sub(used);
            if left < 200 {
                left_out += 1;
                continue;
            }
            // Hidden before it is cut: half a key at the end would pass for words.
            let clean = crate::assist::hide_keys(&words, secrets);
            let hidden = clean.is_some();
            let (head, more) =
                crate::node::head(clean.as_deref().unwrap_or(&words), (most / share).min(left));
            used += head.chars().count();
            let readers = self.nodes.iter().filter(|x| x.note_inputs.contains(&n.id));
            let readers: Vec<usize> = readers.map(|x| x.id).take(20).collect();
            let mut line = format!("[note {}] {kind}", n.id);
            if picked(n) {
                line.push_str(", selected");
            }
            if !readers.is_empty() {
                line.push_str(&format!(", read by nodes {readers:?}"));
            }
            if more {
                line.push_str(", only its beginning");
            }
            out.push_str(&format!("{line}\n{head}\n\n"));
            // Written back whole, a hidden key or the rest of a long one would be gone.
            if !more && !hidden {
                sent.notes.insert(n.id, mark(n));
            }
        }
        if left_out > 0 {
            out.push_str(&format!("… {left_out} more notes are not shown.\n"));
        }
        out
    }

    /// The changes of notes in an answer that hold on the canvas as it is now.
    pub(crate) fn checked_notes(
        &self,
        reply: &Reply,
        sent: &Sent,
        notes: &mut Vec<String>,
    ) -> Vec<NoteChange> {
        let lang = self.config.lang;
        let mut out = Vec::new();
        let mut held = false;
        for said in reply.notes.iter().take(MOST) {
            let mut said = said.clone();
            said.rows.truncate(MOST_ROWS);
            for row in &mut said.rows {
                row.truncate(MOST_COLS);
            }
            let size = |rows: &[Vec<String>]| {
                let cols = rows.iter().map(Vec::len).max().unwrap_or_default();
                (rows.len(), cols)
            };
            let row = |mark, key, rows: &[Vec<String>], text: &str| {
                let (r, c) = size(rows);
                let lines: Vec<String> = if rows.is_empty() {
                    text.lines().map(|l| format!("+ {l}")).collect()
                } else {
                    (rows.iter())
                        .map(|r| format!("+ {}", crate::assist::one_line(&r.join(" | "), 200)))
                        .collect()
                };
                let first = text.trim().lines().next().unwrap_or_default();
                Some(Did {
                    mark,
                    text: t(lang, key)
                        .replace("{r}", &r.to_string())
                        .replace("{c}", &c.to_string())
                        .replace("{text}", &crate::assist::one_line(first, 40)),
                    node: None,
                    lines,
                })
            };
            if said.id == 0 {
                let words = std::mem::take(&mut said.text);
                if !said.rows.is_empty() {
                    let did = row(Mark::Added, "표 추가: {r}행 × {c}열", &said.rows, "");
                    out.push(NoteChange {
                        said: said.clone(),
                        did,
                    });
                    said.rows.clear();
                }
                if !words.trim().is_empty() {
                    let did = row(Mark::Added, "메모 추가: {text}", &[], &words);
                    said.text = words;
                    out.push(NoteChange { said, did });
                }
                continue;
            }
            let there = self.notes.iter().find(|n| n.id == said.id && !n.is_image());
            let Some(note) = there else {
                notes.push(t(lang, "답이 말한 메모·표가 캔버스에 없습니다.").to_string());
                continue;
            };
            // A table takes rows and a memo takes words.
            let table = note.table.as_ref().filter(|_| note.is_table());
            let same = match table {
                Some(t) => {
                    said.text.clear();
                    t.rows.len() == said.rows.len()
                        && (t.rows.iter().zip(&said.rows)).all(|(a, b)| a.iter().eq(b.iter()))
                }
                None => {
                    said.rows.clear();
                    note.text == said.text
                }
            };
            if same {
                said.rows.clear();
                said.text.clear();
            }
            let writes = !said.rows.is_empty() || !said.text.trim().is_empty();
            if writes && sent.notes.get(&said.id) != Some(&mark(note)) {
                held = true;
                continue;
            }
            let did = match (writes, table) {
                (false, _) if said.read_by.is_empty() => continue,
                (false, _) => None,
                (true, Some(_)) => row(Mark::Changed, "표 고침: {r}행 × {c}열", &said.rows, ""),
                (true, None) => row(Mark::Changed, "메모 고침: {text}", &[], &said.text),
            };
            out.push(NoteChange { said, did });
        }
        if held {
            notes.push(
                t(
                    lang,
                    "AI가 전부 읽지 않았거나 그 사이에 바뀐 메모·표는 고치지 않았습니다.",
                )
                .to_string(),
            );
        }
        out
    }

    /// Makes them. `at`: where the new ones go, under one another. `card`: the node an id in
    /// the answer stands for. Gives what was done and the first new note's place.
    pub(crate) fn take_notes(
        &mut self,
        changes: Vec<NoteChange>,
        at: Option<[f32; 2]>,
        card: impl Fn(usize) -> Option<usize>,
    ) -> (Vec<Did>, Option<[f32; 2]>) {
        let lang = self.config.lang;
        let (mut did, mut shown) = (Vec::new(), None);
        let mut next = at;
        for NoteChange { said, did: row } in changes {
            let id = if said.id > 0 {
                self.rewrite_note(&said);
                said.id
            } else {
                let made = if said.rows.is_empty() {
                    let id = self.add_note(next);
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        n.size = memo_size(&said.text);
                        n.text = said.text.clone();
                    }
                    Some(id)
                } else {
                    self.add_table_from_rows(said.rows.clone(), next, "")
                };
                let Some(id) = made else {
                    continue;
                };
                // The person is not put into it: they may be writing somewhere else.
                self.note_focus = None;
                self.note_cell = None;
                if let Some((pos, size)) = self.clear_of_others(id) {
                    shown = shown.or(Some(pos));
                    next = Some([pos[0], pos[1] + size[1] + 24.0]);
                }
                id
            };
            did.extend(row);
            for to in said.read_by.iter().filter_map(|id| card(*id)) {
                let Some(note) = self.notes.iter().find(|n| n.id == id) else {
                    break;
                };
                let name = if note.is_table() { "표" } else { "메모지" };
                let name = t(lang, name);
                let node = self.nodes.iter_mut().find(|n| n.id == to);
                if let Some(node) = node.filter(|n| crate::notelink::takes_note(n, note)) {
                    node.note_inputs.push(id);
                    did.push(Did {
                        mark: Mark::Linked,
                        text: t(lang, "'{from}' → '{to}' 연결")
                            .replace("{from}", name)
                            .replace("{to}", &node.title),
                        node: Some(to),
                        lines: Vec::new(),
                    });
                }
            }
        }
        self.refresh_note_feeds();
        self.mark_dirty();
        (did, shown)
    }

    /// Puts an answer's words or cells in the place of a note's own.
    fn rewrite_note(&mut self, said: &NoteSaid) {
        let id = said.id;
        let Some(n) = self.notes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        if !said.text.trim().is_empty() {
            n.text.clone_from(&said.text);
        }
        if said.rows.is_empty() {
            return;
        }
        let Some(tb) = n.table.as_mut() else {
            return;
        };
        let was = (tb.rows.len().max(1), tb.cols());
        let made = crate::node::NoteTable::from_rows(said.rows.clone());
        let now = (made.rows.len(), made.cols());
        tb.rows = made.rows;
        tb.filter = None;
        // Colours and joined cells are of places in the table there was.
        if was != now {
            tb.merges.clear();
            tb.fills.clear();
            tb.sides.clear();
            tb.heights.clear();
        }
        if was.1 != now.1 {
            tb.widths.clear();
            tb.aligns.clear();
        }
        tb.clean();
        let high = crate::tables::data_h(n) * (now.0 as f32 / was.0 as f32 - 1.0);
        n.size[1] = (n.size[1] + high).max(60.0);
        if self.note_cell.is_some_and(|c| c.0 == id) {
            self.note_cell = None;
        }
        if self.table_sel.is_some_and(|s| s.id == id) {
            self.table_sel = None;
        }
        self.table_fit.push(id);
    }

    /// Moves a new note down until it lies on no card and no other note; its place and size.
    fn clear_of_others(&mut self, id: usize) -> Option<([f32; 2], [f32; 2])> {
        let n = self.notes.iter().find(|n| n.id == id)?;
        let (mut pos, size) = (n.pos, n.size);
        let cards = self.nodes.iter().map(|n| n.spot(self.zoom));
        let others = self.notes.iter().filter(|n| n.id != id);
        let taken: Vec<([f32; 2], [f32; 2])> = cards
            .chain(others.map(|n| (n.pos, n.size)))
            // Those beside its way down are not in it.
            .filter(|(at, s)| at[0] < pos[0] + size[0] && at[0] + s[0] > pos[0])
            .collect();
        for _ in 0..=taken.len() {
            let on =
                |(at, s): &&([f32; 2], [f32; 2])| at[1] < pos[1] + size[1] && at[1] + s[1] > pos[1];
            let Some((at, s)) = taken.iter().find(on) else {
                break;
            };
            pos[1] = at[1] + s[1] + 24.0;
        }
        let n = self.notes.iter_mut().find(|n| n.id == id)?;
        n.pos = pos;
        Some((pos, size))
    }
}

/// A memo's size for the words in it, about.
fn memo_size(text: &str) -> [f32; 2] {
    let wide = |c: char| if c.is_ascii() { 7.0 } else { 13.0 };
    let lines = text.lines().map(|l| {
        let long: f32 = l.chars().map(wide).sum();
        (long / 250.0).ceil().max(1.0)
    });
    let high = lines.sum::<f32>() * 20.0 + 50.0;
    [280.0, high.clamp(150.0, 520.0)]
}
