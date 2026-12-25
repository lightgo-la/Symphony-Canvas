//! Notes as sources: a table, a text, a memo or a picture on the canvas linked into a node,
//! which is sent what it holds as if it were an earlier node's answer.
//!
//! Notes have numbers of their own (a node and a note can both be 3), and a deleted note's
//! number is used again. So a node keeps its notes apart from its inputs (`note_inputs`),
//! and a link to a note that is gone is dropped at once (`feed_notes`).

use crate::i18n::{Lang, t};
use crate::node::{CanvasNote, PORT_HIT, PromptNode, out_port};
use crate::state::App;
use std::sync::Arc;

/// Where the numbers of notes begin among link sources (`App::linking`, the unlink actions):
/// far past any node's (`store` brings larger ones near).
const NOTE_LINK: usize = usize::MAX / 2;

/// The largest text file a drop makes a note of, in characters.
const MAX_NOTE_CHARS: usize = 50_000;
/// The largest spreadsheet a drop reads there and then, to see whether it fits a table.
const MAX_TABLE_BYTES: u64 = 2 * 1024 * 1024;

/// Note `id` as a link source.
pub(crate) fn link_id(id: usize) -> usize {
    NOTE_LINK + id
}

/// The note a link source is, if one.
pub(crate) fn note_of(src: usize) -> Option<usize> {
    src.checked_sub(NOTE_LINK)
}

/// What a linked note hands its node.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteFeed {
    pub id: usize,
    /// What the node calls it: "Table 2".
    pub title: String,
    /// Its words (a table as Markdown); empty for a picture.
    pub text: String,
    /// A picture's file; empty when it was not kept.
    pub image: Option<String>,
}

impl NoteFeed {
    fn of(note: &CanvasNote, lang: Lang) -> NoteFeed {
        let kind = if note.is_image() {
            "이미지"
        } else if note.is_table() {
            "표"
        } else if note.is_text_box() {
            "텍스트"
        } else {
            "메모지"
        };
        let text = match &note.table {
            _ if note.is_image() => String::new(),
            Some(tb) if note.is_table() => {
                let blank = tb.rows.iter().flatten().all(|c| c.trim().is_empty());
                if blank {
                    String::new()
                } else {
                    tb.to_markdown()
                }
            }
            _ => note.text.clone(),
        };
        NoteFeed {
            id: note.id,
            title: format!("{} {}", t(lang, kind), note.id),
            text,
            image: note.image.clone(),
        }
    }
}

/// Gives each node what its notes hold now, and drops its links to notes that are gone.
pub(crate) fn feed_notes(nodes: &mut [PromptNode], notes: &[CanvasNote], lang: Lang) {
    for node in nodes {
        if node.note_inputs.is_empty() {
            if !node.note_feed.is_empty() {
                node.note_feed = Arc::default();
            }
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        node.note_inputs
            .retain(|id| notes.iter().any(|n| n.id == *id) && seen.insert(*id));
        let feed: Vec<NoteFeed> = node
            .note_inputs
            .iter()
            .filter_map(|id| notes.iter().find(|n| n.id == *id))
            .map(|n| NoteFeed::of(n, lang))
            .collect();
        if *node.note_feed != feed {
            node.note_feed = Arc::new(feed);
        }
    }
}

impl PromptNode {
    /// The linked notes with words in them, as inputs.
    pub(crate) fn note_docs(&self) -> impl Iterator<Item = crate::exec::InputDoc> + '_ {
        self.note_feed
            .iter()
            .filter(|f| !f.text.trim().is_empty())
            .map(|f| crate::exec::InputDoc {
                title: f.title.clone(),
                text: f.text.clone(),
            })
    }

    /// The files of the linked pictures.
    pub(crate) fn note_pictures(&self) -> Vec<&str> {
        self.note_feed
            .iter()
            .filter_map(|f| f.image.as_deref())
            .collect()
    }

    /// Links into this node, from nodes and notes.
    pub(crate) fn link_count(&self) -> usize {
        self.inputs.len() + self.note_inputs.len()
    }
}

/// Whether a link from `note` can go into `node`.
pub(crate) fn takes_note(node: &PromptNode, note: &CanvasNote) -> bool {
    !node.note_inputs.contains(&note.id) && (!note.is_image() || node.mode.traits().pictures)
}

impl App {
    pub(crate) fn refresh_note_feeds(&mut self) {
        feed_notes(&mut self.nodes, &self.notes, self.config.lang);
    }

    /// The note being linked, while one is.
    pub(crate) fn linking_note(&self) -> Option<&CanvasNote> {
        let id = note_of(self.linking?)?;
        self.notes.iter().find(|n| n.id == id)
    }

    /// Where a note is on the screen, as a card's rect.
    pub(crate) fn note_box(&self, note: &CanvasNote) -> [f32; 4] {
        let r = self.note_on_screen(note).1;
        [r.min.x, r.min.y, r.max.x, r.max.y]
    }

    /// The note whose port is at `p`, as a link source.
    pub(crate) fn note_port_at(&self, p: egui::Pos2) -> Option<usize> {
        self.notes.iter().rev().find_map(|n| {
            let [x, y] = out_port(self.note_box(n));
            (p.distance(egui::pos2(x, y)) < PORT_HIT).then(|| link_id(n.id))
        })
    }

    /// Links note `note` into node `dst`: one undo step.
    pub(crate) fn link_note(&mut self, note: usize, dst: usize) {
        let lang = self.config.lang;
        self.linking = None;
        let (Some(n), Some(node)) = (
            self.notes.iter().find(|n| n.id == note),
            self.nodes.iter().find(|n| n.id == dst),
        ) else {
            return;
        };
        if node.note_inputs.contains(&note) {
            self.status = t(lang, "이미 연결되어 있습니다.").to_string();
            return;
        }
        if !takes_note(node, n) {
            self.status = t(
                lang,
                "이 노드의 모드는 그림을 받지 않습니다. 일반 노드에 연결하세요.",
            )
            .to_string();
            return;
        }
        self.push_undo();
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == dst) {
            node.note_inputs.push(note);
        }
        self.refresh_note_feeds();
        self.status = t(lang, "노드를 연결했습니다.").to_string();
        self.mark_dirty();
    }

    /// Whether a data analysis node with nothing to read yet is there for a dropped file.
    pub(crate) fn data_node_waits(&self) -> bool {
        self.nodes.iter().any(|n| {
            n.mode == crate::node::NodeMode::DataProfile
                && n.attachments.is_empty()
                && n.link_count() == 0
        })
    }

    /// A spreadsheet file dropped on the empty canvas as a table, when all of it fits one;
    /// false for one too large, or of several sheets or tables (those are analyzed instead).
    pub(crate) fn drop_as_table(&mut self, path: &str, at: Option<[f32; 2]>) -> bool {
        let file = std::path::Path::new(path);
        let lower = path.to_lowercase();
        let excel = lower.ends_with(".xlsx");
        if !(excel || lower.ends_with(".csv") || lower.ends_with(".tsv"))
            || !std::fs::metadata(file).is_ok_and(|m| m.len() <= MAX_TABLE_BYTES)
        {
            return false;
        }
        if excel {
            let sheets = crate::attach::read_capped(file, MAX_TABLE_BYTES)
                .and_then(|b| crate::attach::excel_sheets(&b));
            if !sheets.is_ok_and(|s| s.iter().filter(|(.., rows)| !rows.is_empty()).count() == 1) {
                return false;
            }
        }
        let Ok((rows, 1)) = crate::tables::read_table_file(file) else {
            return false;
        };
        let fits = rows.len() <= crate::node::TABLE_MAX_ROWS
            && rows.iter().all(|r| {
                r.len() <= crate::node::TABLE_MAX_COLS
                    && r.iter()
                        .all(|c| c.chars().count() <= crate::node::TABLE_CELL_MAX)
            });
        let name = crate::attach::file_name(path);
        fits && self.add_table_from_rows(rows, at, &name).is_some()
    }

    /// A text or document file dropped on the canvas: onto a node that takes files it is
    /// attached there; elsewhere it becomes a note with its words.
    pub(crate) fn drop_text_file(&mut self, path: &str, hit: Option<usize>, at: Option<[f32; 2]>) {
        let lang = self.config.lang;
        let takes =
            |n: &PromptNode| n.mode.takes_files() && n.mode != crate::node::NodeMode::Transcribe;
        if let Some(id) = hit.filter(|id| self.nodes.iter().any(|n| n.id == *id && takes(n))) {
            self.push_undo();
            self.attach_files(id, vec![path.to_string()]);
            return;
        }
        let name = crate::attach::file_name(path);
        let limit = crate::attach::max_bytes(path);
        let read = crate::attach::read_capped(std::path::Path::new(path), limit)
            .and_then(|b| crate::attach::text_of(path, &b))
            .and_then(|text| {
                if text.chars().count() > MAX_NOTE_CHARS {
                    Err("파일이 너무 큽니다".to_string())
                } else {
                    Ok(text.replace("\r\n", "\n"))
                }
            });
        match read {
            Ok(text) => {
                let id = self.add_note(at);
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.text = text;
                    n.size = [320.0, 220.0];
                }
                self.note_focus = None;
                self.status =
                    t(lang, "글 파일을 메모지로 가져왔습니다: {name}").replace("{name}", &name);
            }
            Err(e) => {
                self.status = format!("{name}: {}", crate::i18n::translated(lang, &e));
            }
        }
    }
}
