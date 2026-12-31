//! Canvas versions: what the canvas was when a run started, kept so a result can be traced
//! to the canvas that made it, two versions compared, and an older one put back.
//!
//! A version is the nodes without their results (outputs, timings, usage …) and the run
//! variables (a value whose name looks like a secret is left out). Its id is a hash of what
//! changes a run: layout, colours, notes and schedules do not make a new version. Versions
//! live next to the save file, per document (`<save>-versions/<doc id>/<hash>.json`); the
//! newest `KEEP` are kept.

use std::path::PathBuf;

use crate::i18n::{Lang, t};
use crate::node::PromptNode;
use crate::store::RunVar;

/// Versions kept per document.
pub const KEEP: usize = 100;

/// Results of a run, not part of a version at all.
const RUNTIME: &[&str] = &[
    "output",
    "run_count",
    "last_skills",
    "feedback",
    "branch_taken",
    "branch_skipped",
    "last_fingerprint",
    "reused",
    "answered_by",
    "made_by",
    "outside_output",
    "image_path",
    "audio_path",
    "last_secs",
    "last_usage",
    "last_cost",
    "prev_output",
    "output_edited",
    "kept_edit",
    "said",
    "last_done",
    "input_legacy",
];

/// Kept in a version (put back on restore) but not what makes one: how the card looks and
/// where it sits, notes for people, and when it runs on its own.
const LOOK: &[&str] = &[
    "pos",
    "memo",
    "memo_style",
    "accent",
    "radius",
    "card_bg",
    "title_only",
    "prompt_only",
    "picture_only",
    "frameless",
    "symbol",
    "symbol_text",
    "width_scale",
    "height_scale",
    "fold_scale",
    "sched",
    "watch_files",
    "trust_inputs",
];

/// Document-level things beside the nodes: the document's id (whose versions are whose)
/// and its evaluation suites.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocExtras {
    /// What a newer version wrote beside the nodes: kept, and written back.
    #[serde(flatten)]
    pub rest: crate::node::Rest,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suites: Vec<crate::evals::Suite>,
    /// What the canvas remembers between runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<crate::memory::MemoryItem>,
    /// The AI answers on the results, kept with the document: opened again, it has them. The
    /// app's own start takes only the pinned ones (`LiveAi::kept_for_a_start`). Only in the
    /// saved file: the app keeps them in the AI window's list.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::store::lenient_vec"
    )]
    pub(crate) ai_answers: Vec<crate::liveai::Answer>,
    /// Selections kept under a number (Ctrl+1 to 9): the number and its node ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<(u8, Vec<usize>)>,
    /// The lowest number no note has had yet (0: none was made since this is kept).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub next_note: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub fn new_doc_id() -> String {
    crate::otel::random_hex(8)
}

/// One saved version.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub hash: String,
    pub saved: u64,
    pub nodes: Vec<serde_json::Value>,
    #[serde(default)]
    pub vars: Vec<RunVar>,
    /// The version records its "run only on failure" links. Versions saved before
    /// 2026-12-12 left them out: a link there may have been one.
    #[serde(default)]
    pub error_paths: bool,
    /// The notes its cards link are still the ones with those numbers. Versions saved before
    /// 2026-12-26 come from when a deleted note's number was used again.
    #[serde(default)]
    pub note_ids: bool,
}

impl Version {
    /// `cards`, for comparing with or going back from the canvas `now`: a version that did
    /// not record its error paths keeps the ones `now` has on links it still has (read as
    /// written, every such link came back as a normal one).
    pub fn cards_over(&self, now: &[PromptNode]) -> Vec<PromptNode> {
        let mut cards = self.cards();
        if !self.error_paths {
            for c in cards.iter_mut() {
                if let Some(n) = now.iter().find(|n| n.id == c.id) {
                    c.error_inputs = n
                        .error_inputs
                        .iter()
                        .copied()
                        .filter(|src| c.inputs.contains(src))
                        .collect();
                }
            }
        }
        if !self.note_ids {
            for c in cards.iter_mut() {
                let still = now.iter().find(|n| n.id == c.id);
                c.note_inputs
                    .retain(|id| still.is_some_and(|n| n.note_inputs.contains(id)));
            }
        }
        cards
    }

    /// The nodes, as cards (results empty): a fresh card with the version's fields on it,
    /// since results were left out.
    pub fn cards(&self) -> Vec<PromptNode> {
        let blank = serde_json::to_value(PromptNode::new(
            0,
            String::new(),
            String::new(),
            true,
            [0.0, 0.0],
        ))
        .unwrap_or_default();
        self.nodes
            .iter()
            .filter_map(|v| {
                let mut card = blank.clone();
                if let (Some(to), Some(from)) = (card.as_object_mut(), v.as_object()) {
                    for (k, val) in from {
                        to.insert(k.clone(), val.clone());
                    }
                }
                serde_json::from_value(card).ok()
            })
            .collect()
    }
}

/// A node as kept in a version.
fn kept(node: &PromptNode) -> serde_json::Value {
    let mut v = serde_json::to_value(node).unwrap_or_default();
    if let Some(map) = v.as_object_mut() {
        for k in RUNTIME {
            map.remove(*k);
        }
    }
    v
}

/// The version of a canvas now.
pub fn of(nodes: &[PromptNode], vars: &[RunVar]) -> Version {
    let kept_nodes: Vec<serde_json::Value> = nodes.iter().map(kept).collect();
    let mut shape: Vec<serde_json::Value> = kept_nodes.clone();
    for v in shape.iter_mut() {
        if let Some(map) = v.as_object_mut() {
            for k in LOOK {
                map.remove(*k);
            }
        }
    }
    shape.sort_by_key(|v| v["id"].as_u64());
    let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
    // serde_json maps keep keys sorted, so equal canvases give equal text.
    let text = serde_json::json!({"nodes": shape, "vars": names}).to_string();
    let hash = crate::skills::sha256_hex(text.as_bytes())[..16].to_string();
    Version {
        hash,
        saved: crate::state::unix_now(),
        nodes: kept_nodes,
        vars: vars
            .iter()
            .map(|v| RunVar {
                name: v.name.clone(),
                value: if v.is_secret() {
                    String::new()
                } else {
                    v.value.clone()
                },
            })
            .collect(),
        error_paths: true,
        note_ids: true,
    }
}

/// The name a document's history folders go by: its id's letters and digits only. A file
/// can carry any id (a path among them): every folder of a document is found by this,
/// never by the id as written. None when nothing is left.
pub fn safe_id(doc_id: &str) -> Option<String> {
    let safe: String = doc_id.chars().filter(char::is_ascii_alphanumeric).collect();
    (!safe.is_empty()).then_some(safe)
}

/// Folder of a document's versions (None: no save path).
pub fn dir(doc_id: &str) -> Option<PathBuf> {
    let store = crate::store::store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    Some(
        store
            .with_file_name(format!("{stem}-versions"))
            .join(safe_id(doc_id)?),
    )
}

/// In a document's version folder: the document files it was last opened from or saved
/// to (newest first), so start-up pruning can tell a document that is gone from one that
/// is still there.
const FILES: &str = "files.txt";
/// Files remembered per document.
const FILES_KEPT: usize = 8;

/// Notes that document `doc_id` is (also) the file `file`.
pub fn note_file(doc_id: &str, file: &std::path::Path) {
    if let Some(folder) = dir(doc_id) {
        note_file_at(&folder, file);
    }
}

/// `note_file` with the folder already found (`dir`).
pub fn note_file_at(folder: &std::path::Path, file: &std::path::Path) {
    let file = file.display().to_string();
    let marker = folder.join(FILES);
    let mut lines = vec![file.clone()];
    if let Ok(text) = std::fs::read_to_string(&marker) {
        lines.extend(
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && *l != file)
                .map(str::to_string),
        );
    }
    lines.truncate(FILES_KEPT);
    // Whole or not at all: emptied by a full disk, the document read as gone, and its
    // history was the first to be cleared (12-24, B6).
    if std::fs::create_dir_all(folder).is_ok() {
        let _ = crate::store::replace_file(&marker, lines.join("\n").as_bytes());
    }
}

/// Every document file noted in any history folder.
pub(crate) fn known_files() -> Vec<PathBuf> {
    let Some(root) = history_roots().into_iter().next() else {
        return Vec::new();
    };
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten();
    folders
        .filter_map(|e| std::fs::read_to_string(e.path().join(FILES)).ok())
        .flat_map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether a document whose history folder is `name` is still somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Life {
    /// Every file it was opened from or saved to is gone.
    Gone,
    /// Nothing noted (a history from before files were noted).
    Unknown,
    /// One of its files is there, or may be: on a drive or a server not connected now.
    Alive,
}

/// The drive, server share or mount `file` is on cannot be reached: nothing is known of the
/// file. A document on a USB stick that was out counted as gone, and its history could be
/// cleared (12-23, s7).
pub(crate) fn out_of_reach(file: &std::path::Path) -> bool {
    use std::path::Component;
    let mut root = PathBuf::new();
    let mut parts = file.components();
    for c in parts.by_ref() {
        root.push(c);
        if c == Component::RootDir {
            break;
        }
    }
    if cfg!(windows) {
        return file.is_absolute() && !root.exists();
    }
    // `/Volumes/X`, `/mnt/x`, `/media/kim/X`, `/run/media/kim/X`.
    let names: Vec<_> = parts.map(|c| c.as_os_str().to_string_lossy()).collect();
    let deep = match names.iter().map(|n| &**n).collect::<Vec<_>>()[..] {
        ["Volumes" | "mnt", _, _, ..] => 2,
        ["media", _, _, _, ..] => 3,
        ["run", "media", _, _, _, ..] => 4,
        _ => return false,
    };
    root.extend(names.iter().take(deep).map(|n| &**n));
    !root.exists()
}

fn life_of(versions_root: &std::path::Path, name: &str) -> Life {
    match std::fs::read_to_string(versions_root.join(name).join(FILES)) {
        Err(_) => Life::Unknown,
        Ok(text) => {
            let there = text
                .lines()
                .map(str::trim)
                .map(std::path::Path::new)
                .any(|l| !l.as_os_str().is_empty() && (l.exists() || out_of_reach(l)));
            if there { Life::Alive } else { Life::Gone }
        }
    }
}

/// Saves the version (again, when it is there: a run of an earlier canvas makes it the
/// newest, or pruning took the very version being run), and keeps the newest `KEEP`.
pub fn save(doc_id: &str, version: &Version) -> Result<(), String> {
    let dir = dir(doc_id).ok_or("저장 위치를 알 수 없습니다")?;
    let path = dir.join(format!("{}.json", version.hash));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec(version).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    prune(&dir);
    Ok(())
}

/// Keeps the `KEEP` newest version files by their time on disk: parsing every version
/// (a whole canvas each) at every run start only to count them was the slow part.
fn prune(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, old) in files.iter().skip(KEEP) {
        let _ = std::fs::remove_file(old);
    }
}

/// Document folders kept per history root (versions, evaluation results) besides the
/// current one: every fresh start made a new id, and their folders were never removed.
pub const KEEP_DOCS: usize = 30;
/// Most a history root may hold; the oldest documents' folders go first.
pub const MAX_ROOT_BYTES: u64 = 1 << 30;

/// The folders holding every document's history: `<save>-versions` and `<save>-evals`.
fn history_roots() -> Vec<PathBuf> {
    let Some(store) = crate::store::store_path() else {
        return Vec::new();
    };
    let Some(stem) = store.file_stem().map(|s| s.to_string_lossy().to_string()) else {
        return Vec::new();
    };
    ["versions", "evals"]
        .iter()
        .map(|kind| store.with_file_name(format!("{stem}-{kind}")))
        .collect()
}

/// One file of a document folder as pruning counts it: its place in the folder, its
/// length and time. A forked document's copy (a hard link, or a copy with the time kept)
/// has the same, and takes no room of its own.
type FileKey = (String, u64, std::time::SystemTime);

/// The files under `dir` (one level of subfolders deep is enough here: versions are files
/// in the document folder, evaluation runs one folder further down).
fn folder_files(dir: &std::path::Path, depth: u32, prefix: &str, out: &mut Vec<FileKey>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => folder_files(&e.path(), depth - 1, &name, out),
            Ok(t) if t.is_file() => {
                if let Ok(m) = e.metadata() {
                    let at = m.modified().unwrap_or(std::time::UNIX_EPOCH);
                    out.push((name, m.len(), at));
                }
            }
            _ => {}
        }
    }
}

/// Keeps every history root within `KEEP_DOCS` document folders and `MAX_ROOT_BYTES`.
/// A document whose files are all gone goes first, one never noted next; one whose file
/// is still there is kept whatever the count, and goes only past the size, oldest first.
/// The current document's folder is never removed.
pub fn prune_old_documents(current: &str) {
    prune_documents(current, KEEP_DOCS, MAX_ROOT_BYTES);
}

fn prune_documents(current: &str, keep: usize, max_bytes: u64) {
    let roots = history_roots();
    let Some(versions_root) = roots.first().cloned() else {
        return;
    };
    let current = safe_id(current).unwrap_or_default();
    for root in &roots {
        prune_root(root, &current, keep, max_bytes, &|name| {
            life_of(&versions_root, name)
        });
    }
}

fn prune_root(
    root: &std::path::Path,
    current: &str,
    keep: usize,
    max_bytes: u64,
    life: &dyn Fn(&str) -> Life,
) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut docs: Vec<(Life, std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == current {
                return None;
            }
            let at = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((life(&name), at, e.path()))
        })
        .collect();
    // In the order they are kept: documents still there, then the unknown, then the
    // gone; newest first in each.
    docs.sort_by_key(|d| std::cmp::Reverse((d.0, d.1)));
    let mut counted: std::collections::HashSet<FileKey> = std::collections::HashSet::new();
    let mut total = 0;
    let room = |dir: &std::path::Path, counted: &std::collections::HashSet<FileKey>| {
        let mut files = Vec::new();
        folder_files(dir, 2, "", &mut files);
        let bytes: u64 = files
            .iter()
            .filter(|f| !counted.contains(*f))
            .map(|f| f.1)
            .sum();
        (files, bytes)
    };
    if !current.is_empty() {
        let (files, bytes) = room(&root.join(current), &counted);
        total += bytes;
        counted.extend(files);
    }
    // The current document counts as one of the kept.
    let mut others = 0;
    for (life, _, path) in &docs {
        let (files, bytes) = room(path, &counted);
        let by_count = *life != Life::Alive && others + 1 >= keep;
        if by_count || total + bytes > max_bytes {
            let _ = std::fs::remove_dir_all(path);
        } else {
            total += bytes;
            counted.extend(files);
            if *life != Life::Alive {
                others += 1;
            }
        }
    }
}

/// Starts document `to` with a copy of document `from`'s history ("save as" made it a
/// document of its own). Hard links where the disk allows: versions never change once
/// written. Both ids are the folders' names (`safe_id`): the id a file carries never
/// names a folder of its own.
pub fn fork_history(from: &str, to: &str) {
    let (Some(from), Some(to)) = (safe_id(from), safe_id(to)) else {
        return;
    };
    if from == to {
        return;
    }
    crate::assist::fork_talk(&from, &to);
    for root in history_roots() {
        let (src, dst) = (root.join(&from), root.join(&to));
        if !src.is_dir() || dst.exists() {
            continue;
        }
        copy_tree(&src, &dst, 2);
    }
}

fn copy_tree(src: &std::path::Path, dst: &std::path::Path, depth: u32) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    if std::fs::create_dir_all(dst).is_err() {
        return;
    }
    for e in entries.flatten() {
        let (from, to) = (e.path(), dst.join(e.file_name()));
        match e.file_type() {
            // The files the original was are not the copy's.
            Ok(_) if e.file_name() == FILES => {}
            Ok(t) if t.is_dir() && depth > 0 => copy_tree(&from, &to, depth - 1),
            // A copy where a hard link cannot be made (another disk, FAT).
            Ok(t) if t.is_file() && std::fs::hard_link(&from, &to).is_err() => {
                let _ = std::fs::copy(&from, &to);
            }
            _ => {}
        }
    }
}

type Read = std::collections::HashMap<
    std::path::PathBuf,
    (u64, std::time::SystemTime, std::sync::Arc<Version>),
>;
/// The version files read so far (see `list`).
static READ: std::sync::LazyLock<std::sync::Mutex<Read>> =
    std::sync::LazyLock::new(Default::default);

/// Lets go of the versions `list` keeps.
pub(crate) fn forget_read() {
    // Being read right now: they go at the next close.
    if let Ok(mut read) = READ.try_lock() {
        *read = Read::default();
    }
}

/// The document's versions, newest first.
pub fn list(doc_id: &str) -> Vec<std::sync::Arc<Version>> {
    let Some(dir) = dir(doc_id) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    // Versions are written once and never changed: each file is read once and kept while
    // its size and time stay the same. Read again every two seconds while the window was
    // open, 100 versions of a 5,000-card canvas were 500 MB to parse each time.
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<std::sync::Arc<Version>> = Vec::new();
    let mut present = std::collections::HashSet::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(meta) = e.metadata() else {
            continue;
        };
        let stamp = (meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH));
        present.insert(path.clone());
        match read.get(&path) {
            Some((len, at, v)) if (*len, *at) == stamp => out.push(std::sync::Arc::clone(v)),
            _ => {
                let Some(v) = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|t| serde_json::from_str::<Version>(&t).ok())
                else {
                    continue;
                };
                let v = std::sync::Arc::new(v);
                read.insert(path, (stamp.0, stamp.1, std::sync::Arc::clone(&v)));
                out.push(v);
            }
        }
    }
    // Pruned versions, and the folders of other documents, leave the memory too.
    let dir_of = |p: &std::path::Path| p.parent().map(std::path::Path::to_path_buf);
    let here = present.iter().next().and_then(|p| dir_of(p));
    read.retain(|p, _| present.contains(p) || dir_of(p) != here);
    if read.len() > 4 * KEEP {
        read.retain(|p, _| present.contains(p));
    }
    out.sort_by(|a, b| b.saved.cmp(&a.saved).then(a.hash.cmp(&b.hash)));
    out
}

pub fn load(doc_id: &str, hash: &str) -> Option<Version> {
    let safe: String = hash.chars().filter(char::is_ascii_hexdigit).collect();
    let text = std::fs::read_to_string(dir(doc_id)?.join(format!("{safe}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// What changed from `old` to `new`, one line per change, by node id, in `lang`.
pub fn diff(old: &[PromptNode], new: &[PromptNode], lang: Lang) -> Vec<String> {
    let mut out = Vec::new();
    let mode = |m: crate::node::NodeMode| t(lang, m.label());
    for n in new {
        let Some(o) = old.iter().find(|o| o.id == n.id) else {
            out.push(format!("+ '{}' ({})", n.title, mode(n.mode)));
            continue;
        };
        let name = &n.title;
        if o.title != n.title {
            out.push(format!(
                "~ '{}' → '{}': {}",
                o.title,
                n.title,
                t(lang, "제목")
            ));
        }
        if o.mode != n.mode {
            out.push(format!(
                "~ '{name}': {} {} → {}",
                t(lang, "모드"),
                mode(o.mode),
                mode(n.mode)
            ));
        }
        if o.prompt != n.prompt {
            let (plus, minus) = line_changes(&o.prompt, &n.prompt);
            let what = t(lang, "프롬프트 +{plus}줄 −{minus}줄")
                .replace("{plus}", &plus.to_string())
                .replace("{minus}", &minus.to_string());
            out.push(format!("~ '{name}': {what}"));
        }
        if o.system != n.system {
            out.push(format!("~ '{name}': {}", t(lang, "시스템 지시")));
        }
        if o.provider != n.provider || o.model != n.model {
            let show = |p: Option<crate::store::Provider>, m: &Option<String>| {
                format!(
                    "{}{}",
                    p.map_or(t(lang, "설정"), |p| p.short()),
                    m.as_deref().map(|m| format!(" · {m}")).unwrap_or_default()
                )
            };
            out.push(format!(
                "~ '{name}': AI {} → {}",
                show(o.provider, &o.model),
                show(n.provider, &n.model)
            ));
        }
        // A link turned into an error path (or back) is a change of links too.
        let links = |p: &PromptNode| {
            let mut i = p.inputs.clone();
            let mut e = p.error_inputs.clone();
            i.sort_unstable();
            e.sort_unstable();
            (i, e)
        };
        if links(o) != links(n) {
            out.push(format!("~ '{name}': {}", t(lang, "연결선")));
        }
        if o.enabled != n.enabled {
            out.push(format!(
                "~ '{name}': {}",
                if n.enabled {
                    t(lang, "켬")
                } else {
                    t(lang, "끔")
                }
            ));
        }
        let rest = |p: &PromptNode| {
            let mut v = kept(p);
            if let Some(map) = v.as_object_mut() {
                for k in LOOK.iter().chain(
                    [
                        "title",
                        "mode",
                        "prompt",
                        "system",
                        "provider",
                        "model",
                        "inputs",
                        "error_inputs",
                        "enabled",
                    ]
                    .iter(),
                ) {
                    map.remove(*k);
                }
            }
            v
        };
        if rest(o) != rest(n) {
            out.push(format!("~ '{name}': {}", t(lang, "세부 설정")));
        }
    }
    for o in old {
        if !new.iter().any(|n| n.id == o.id) {
            out.push(format!("− '{}' ({})", o.title, mode(o.mode)));
        }
    }
    out
}

/// Lines added and removed between two texts (as multisets of lines).
fn line_changes(old: &str, new: &str) -> (usize, usize) {
    let mut left: Vec<&str> = old.lines().collect();
    let mut plus = 0;
    for l in new.lines() {
        match left.iter().position(|x| *x == l) {
            Some(i) => {
                left.remove(i);
            }
            None => plus += 1,
        }
    }
    (plus, left.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: usize, title: &str, prompt: &str) -> PromptNode {
        PromptNode::new(id, title.into(), prompt.into(), true, [0.0, 0.0])
    }

    #[test]
    fn results_and_layout_do_not_make_a_new_version() {
        let mut a = vec![node(1, "A", "요약해"), node(2, "B", "번역해")];
        a[1].inputs = vec![1];
        let v1 = of(&a, &[]);
        a[0].output = "결과".into();
        a[0].run_count = 3;
        a[0].pos = [500.0, 9.0];
        a[0].memo = "메모".into();
        assert_eq!(of(&a, &[]).hash, v1.hash, "results and layout");
        assert!(
            !serde_json::to_string(&of(&a, &[]).nodes)
                .unwrap()
                .contains("결과")
        );
        a[0].prompt = "세 줄로 요약해".into();
        assert_ne!(of(&a, &[]).hash, v1.hash, "a prompt");
        let vars = [RunVar {
            name: "api_key".into(),
            value: "sk-1".into(),
        }];
        let v = of(&a, &vars);
        assert_eq!(v.vars[0].value, "", "a secret-looking value is left out");
    }

    #[test]
    fn diff_names_what_changed() {
        let old = vec![node(1, "A", "줄1\n줄2"), node(2, "B", "x")];
        let mut new = vec![node(1, "A", "줄1\n줄3\n줄4"), node(3, "C", "y")];
        new[0].provider = Some(crate::store::Provider::Claude);
        new[0].inputs = vec![3];
        let d = diff(&old, &new, Lang::Ko);
        let back = of(&new, &[]).cards();
        assert_eq!(back.len(), 2, "a version reads back as cards");
        assert_eq!(back[0].prompt, new[0].prompt);
        assert!(d.iter().any(|l| l.contains("프롬프트 +2줄 −1줄")), "{d:?}");
        assert!(d.iter().any(|l| l.contains("AI 설정 → Claude")), "{d:?}");
        assert!(d.iter().any(|l| l.contains("'A': 연결")), "{d:?}");
        assert!(d.iter().any(|l| l.starts_with("+ 'C'")), "{d:?}");
        assert!(d.iter().any(|l| l.starts_with("− 'B'")), "{d:?}");
        assert!(diff(&old, &old, Lang::Ko).is_empty());
    }

    /// Old documents' history folders go (by count and by size), never the current one's;
    /// a forked document starts with a copy of the history.
    #[test]
    fn old_document_folders_are_pruned_and_forks_copied() {
        let root = crate::store::TestDir::new("pc_hist_prune");
        let make = |name: &str, bytes: usize| {
            let d = root.path().join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("v.json"), vec![b'x'; bytes]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        };
        make("cur", 10);
        for name in ["a", "b", "c", "d"] {
            make(name, 10);
        }
        // Count: the current one plus the two newest others.
        prune_root(root.path(), "cur", 3, u64::MAX, &|_| Life::Unknown);
        let left = |root: &std::path::Path| {
            let mut v: Vec<String> = std::fs::read_dir(root)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        assert_eq!(left(root.path()), ["c", "cur", "d"]);
        // Size: room for the current one and one more.
        prune_root(root.path(), "cur", 30, 25, &|_| Life::Unknown);
        assert_eq!(left(root.path()), ["cur", "d"]);
        // Copying a document's history keeps the original.
        copy_tree(&root.path().join("d"), &root.path().join("e"), 2);
        assert!(root.path().join("e").join("v.json").exists());
        assert!(root.path().join("d").join("v.json").exists());
    }

    /// F4: a document whose file is still there is kept past the count (it went first
    /// by age, though its file was open elsewhere); one whose files are gone goes before
    /// one never noted; a forked copy (hard links) takes no room of its own.
    #[test]
    fn pruning_keeps_documents_still_there_and_counts_a_copy_once() {
        let root = crate::store::TestDir::new("pc_hist_life");
        let make = |name: &str, bytes: usize| {
            let d = root.path().join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("v.json"), vec![b'x'; bytes]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        };
        let left = |root: &std::path::Path| {
            let mut v: Vec<String> = std::fs::read_dir(root)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        // Oldest first: the documents still there are the oldest.
        for name in [
            "alive1", "alive2", "gone1", "unknown1", "gone2", "unknown2", "cur",
        ] {
            make(name, 10);
        }
        let life = |name: &str| match name {
            n if n.starts_with("alive") => Life::Alive,
            n if n.starts_with("gone") => Life::Gone,
            _ => Life::Unknown,
        };
        // Room for the current one and two others besides those still there.
        prune_root(root.path(), "cur", 3, u64::MAX, &life);
        assert_eq!(
            left(root.path()),
            ["alive1", "alive2", "cur", "unknown1", "unknown2"]
        );
        // Past the size, those still there go too, oldest first.
        prune_root(root.path(), "cur", 30, 25, &life);
        assert_eq!(left(root.path()), ["alive2", "cur"]);
        // A fork's hard links are the same files: room for both.
        let forks = crate::store::TestDir::new("pc_hist_fork");
        let d = forks.path().join("x");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("v.json"), vec![b'x'; 10]).unwrap();
        copy_tree(&d, &forks.path().join("y"), 2);
        prune_root(forks.path(), "x", 30, 15, &|_| Life::Unknown);
        assert_eq!(left(forks.path()), ["x", "y"], "a copy counted twice");
    }

    /// F4: the files a document was opened from or saved to say whether it is still
    /// somewhere, and start-up pruning goes by them (the app's own test folders here).
    #[test]
    fn a_documents_noted_files_say_whether_it_is_still_there() {
        let files = crate::store::TestDir::new("pc_hist_files");
        let there = files.path().join("there.json");
        std::fs::write(&there, b"{}").unwrap();
        let gone = files.path().join("gone.json");
        note_file("aaaa1111", &there);
        note_file("aaaa1111", &gone);
        note_file("bbbb2222", &gone);
        for id in ["aaaa1111", "bbbb2222", "cccc3333", "cur00000"] {
            save(id, &of(&[node(1, "A", id)], &[])).unwrap();
        }
        let roots = history_roots();
        assert_eq!(life_of(&roots[0], "aaaa1111"), Life::Alive);
        assert_eq!(life_of(&roots[0], "bbbb2222"), Life::Gone);
        assert_eq!(life_of(&roots[0], "cccc3333"), Life::Unknown);
        // Room for the current one and one more: the one still there stays anyway, the
        // gone one goes before the one never noted.
        prune_documents("cur00000", 2, u64::MAX);
        assert!(dir("aaaa1111").unwrap().exists());
        assert!(!dir("bbbb2222").unwrap().exists());
        assert!(dir("cccc3333").unwrap().exists());
        assert!(dir("cur00000").unwrap().exists());
        // A fork is a document of its own: it does not take the original's files.
        fork_history("aaaa1111", "dddd4444");
        assert_eq!(life_of(&roots[0], "dddd4444"), Life::Unknown);
        assert!(
            dir("dddd4444")
                .unwrap()
                .join(format!(
                    "{}.json",
                    of(&[node(1, "A", "aaaa1111")], &[]).hash
                ))
                .exists()
        );
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    /// F3: the id a file carries never names a folder: history is found, copied and
    /// pruned by its letters and digits only, for versions and evaluation runs alike.
    #[test]
    fn a_files_document_id_names_no_folder() {
        let outside = crate::store::TestDir::new("pc_hist_outside");
        std::fs::write(outside.path().join("secret.txt"), b"mine").unwrap();
        let id = outside.path().display().to_string();
        let roots = history_roots();
        let versions = dir(&id).unwrap();
        assert_eq!(versions.parent(), Some(roots[0].as_path()), "{versions:?}");
        assert_eq!(
            versions.file_name().unwrap().to_string_lossy(),
            safe_id(&id).unwrap()
        );
        let evals = crate::evals::dir(&id, "s").unwrap();
        assert_eq!(
            evals.parent().and_then(|p| p.parent()),
            Some(roots[1].as_path())
        );
        assert_eq!(dir(r"..\..\"), None, "no letters, no folder");
        assert_eq!(crate::evals::dir("../", "s"), None);
        // "Save as" from such a document copies its history, not the folder it names.
        fork_history(&id, "eeee5555");
        assert!(!dir("eeee5555").unwrap().join("secret.txt").exists());
        assert!(outside.path().join("secret.txt").exists());
        // Start-up pruning knows the current document's folder by the same name (with the
        // id as written, it was one more old folder to remove).
        save("../cur-1", &of(&[node(1, "A", "c")], &[])).unwrap();
        prune_documents("../cur-1", 1, u64::MAX);
        assert!(
            dir("../cur-1").unwrap().exists(),
            "pruning removed the current document's history"
        );
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    /// F10: a version saved before 12-12 left error paths out: compared or put back, it
    /// keeps the error paths the canvas has on links it still has (the history named a
    /// link change that was never made, and restoring made them normal links).
    #[test]
    fn an_old_version_keeps_the_error_paths_of_now() {
        let a = node(1, "A", "a");
        let mut b = node(2, "B", "b");
        b.add_input(1);
        b.error_inputs = vec![1];
        let now = vec![a, b];
        let mut json = serde_json::to_value(of(&now, &[])).unwrap();
        json.as_object_mut().unwrap().remove("error_paths");
        for n in json["nodes"].as_array_mut().unwrap() {
            n.as_object_mut().unwrap().remove("error_inputs");
        }
        let old: Version = serde_json::from_value(json).unwrap();
        assert!(!old.error_paths);
        let back = old.cards_over(&now);
        assert_eq!(back[1].error_inputs, vec![1]);
        assert!(
            diff(&back, &now, Lang::Ko).is_empty(),
            "{:?}",
            diff(&back, &now, Lang::Ko)
        );
        // A version that records them puts back what it has.
        let mut plain = now.clone();
        plain[1].error_inputs.clear();
        let recorded = of(&plain, &[]);
        assert!(recorded.cards_over(&now)[1].error_inputs.is_empty());
    }

    /// I6: the comparison of two versions is in the window's language (it was Korean in
    /// every one).
    #[test]
    fn the_comparison_is_in_the_chosen_language() {
        let old = vec![node(1, "A", "1\n2"), node(2, "B", "x")];
        let mut new = vec![node(1, "A2", "1\n3\n4"), node(3, "C", "y")];
        new[0].system = "s".to_string();
        new[0].inputs = vec![3];
        new[0].enabled = false;
        new[0].temperature = Some(0.5);
        new[0].provider = Some(crate::store::Provider::Claude);
        let d = diff(&old, &new, Lang::En);
        let korean: Vec<&String> = d
            .iter()
            .filter(|l| l.chars().any(|c| ('가'..='힣').contains(&c)))
            .collect();
        assert!(korean.is_empty(), "{d:?}");
        for part in [
            "Title",
            "Prompt +2 −1 lines",
            "System instructions",
            "Links",
            "Off",
            "Other settings",
        ] {
            assert!(d.iter().any(|l| l.contains(part)), "{part}: {d:?}");
        }
    }

    /// A "run only on failure" link is part of the canvas: a version keeps it (restored,
    /// it was a normal link), it makes a new version, and the history names it.
    #[test]
    fn a_version_keeps_error_paths() {
        let a = node(1, "A", "a");
        let mut b = node(2, "B", "b");
        b.add_input(1);
        let plain = vec![a.clone(), b.clone()];
        b.error_inputs = vec![1];
        let errored = vec![a, b];
        let v = of(&errored, &[]);
        let back = v.cards();
        let b2 = back.iter().find(|n| n.id == 2).unwrap();
        assert_eq!(b2.inputs, vec![1], "setup: the link itself came back");
        assert_eq!(
            b2.error_inputs,
            vec![1],
            "restoring a version turned the error path into a normal link"
        );
        assert_ne!(of(&plain, &[]).hash, v.hash, "an error path is a change");
        let d = diff(&plain, &errored, Lang::Ko);
        assert!(d.iter().any(|l| l.contains("'B': 연결")), "{d:?}");
    }

    /// A version is parsed once and handed out shared after that; one that changed on
    /// disk is read again, and one that went is gone from the list.
    #[test]
    fn versions_are_read_once_and_followed_on_disk() {
        let doc = new_doc_id();
        let card = |p: &str| {
            let mut n = PromptNode::new(1, "n".to_string(), p.to_string(), true, [0.0, 0.0]);
            n.output = "답".to_string();
            n
        };
        let one = of(&[card("첫 판")], &[]);
        let two = of(&[card("둘째 판, 더 긴 글")], &[]);
        save(&doc, &one).unwrap();
        save(&doc, &two).unwrap();
        let a = list(&doc);
        let b = list(&doc);
        assert_eq!(a.len(), 2);
        assert!(
            a.iter().zip(&b).all(|(x, y)| std::sync::Arc::ptr_eq(x, y)),
            "parsed again"
        );
        let dir = dir(&doc).unwrap();
        // The same file with other content (and size): read again.
        let mut changed = one.clone();
        changed.vars = vec![RunVar {
            name: "v".to_string(),
            ..Default::default()
        }];
        std::fs::write(
            dir.join(format!("{}.json", one.hash)),
            serde_json::to_vec(&changed).unwrap(),
        )
        .unwrap();
        let c = list(&doc);
        let again = c.iter().find(|v| v.hash == one.hash).unwrap();
        assert_eq!(again.vars.len(), 1, "an old copy was handed out");
        std::fs::remove_file(dir.join(format!("{}.json", two.hash))).unwrap();
        assert_eq!(list(&doc).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod repro1223 {
    #[test]
    fn r23_s7_unplugged_drive_is_gone() {
        let d = crate::store::TestDir::new("r23_life");
        std::fs::create_dir_all(d.path().join("doc")).unwrap();
        let (drive, file) = if cfg!(windows) {
            ("Q:\\", "Q:\\work\\a.json\n")
        } else if cfg!(target_os = "macos") {
            ("/Volumes/r23-out", "/Volumes/r23-out/work/a.json\n")
        } else {
            ("/mnt/r23-out", "/mnt/r23-out/work/a.json\n")
        };
        std::fs::write(d.path().join("doc").join(super::FILES), file).unwrap();
        assert!(!std::path::Path::new(drive).exists(), "setup");
        assert!(!matches!(
            super::life_of(d.path(), "doc"),
            super::Life::Gone
        ));
    }
}
