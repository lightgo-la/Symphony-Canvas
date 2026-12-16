//! Canvas versions: what the canvas was when a run started, kept so a result can be traced
//! to the canvas that made it, two versions compared, and an older one put back.
//!
//! A version is the nodes without their results (outputs, timings, usage …) and the run
//! variables (a value whose name looks like a secret is left out). Its id is a hash of what
//! changes a run: layout, colours, notes and schedules do not make a new version. Versions
//! live next to the save file, per document (`<save>-versions/<doc id>/<hash>.json`); the
//! newest `KEEP` are kept.

use std::path::PathBuf;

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
    "outside_output",
    "image_path",
    "audio_path",
    "last_secs",
    "last_usage",
    "last_cost",
    "prev_output",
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
    "sched",
    "watch_files",
    "trust_inputs",
];

/// Document-level things beside the nodes: the document's id (whose versions are whose)
/// and its evaluation suites.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocExtras {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suites: Vec<crate::evals::Suite>,
    /// What the canvas remembers between runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<crate::memory::MemoryItem>,
    /// The AI answers on the results, kept with the document: paid for, they were gone
    /// with the next start or the next document. Only in the saved file: the app keeps
    /// them in the AI window's list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) ai_answers: Vec<crate::liveai::Answer>,
    /// Selections kept under a number (Ctrl+1 to 9): the number and its node ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<(u8, Vec<usize>)>,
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
}

impl Version {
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
                value: if crate::store::looks_secret(&v.name) {
                    String::new()
                } else {
                    v.value.clone()
                },
            })
            .collect(),
    }
}

/// Folder of a document's versions (None: no save path).
pub fn dir(doc_id: &str) -> Option<PathBuf> {
    let store = crate::store::store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    let safe: String = doc_id.chars().filter(char::is_ascii_alphanumeric).collect();
    (!safe.is_empty()).then(|| store.with_file_name(format!("{stem}-versions")).join(safe))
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

/// Bytes of the files under `dir` (one level of subfolders deep is enough here: versions
/// are files in the document folder, evaluation runs one folder further down).
fn folder_bytes(dir: &std::path::Path, depth: u32) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => folder_bytes(&e.path(), depth - 1),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Keeps the newest `KEEP_DOCS` document folders of each history root, and drops the
/// oldest ones while a root holds more than `MAX_ROOT_BYTES`. The current document's
/// folder is never removed.
pub fn prune_old_documents(current: &str) {
    for root in history_roots() {
        prune_root(&root, current, KEEP_DOCS, MAX_ROOT_BYTES);
    }
}

fn prune_root(root: &std::path::Path, current: &str, keep: usize, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut docs: Vec<(std::time::SystemTime, PathBuf, u64)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| e.file_name().to_string_lossy() != current)
        .map(|e| {
            let at = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            let path = e.path();
            let bytes = folder_bytes(&path, 2);
            (at, path, bytes)
        })
        .collect();
    // Newest first.
    docs.sort_by_key(|d| std::cmp::Reverse(d.0));
    let current_bytes = if current.is_empty() {
        0
    } else {
        folder_bytes(&root.join(current), 2)
    };
    let mut total = current_bytes;
    for (i, (_, path, bytes)) in docs.iter().enumerate() {
        // The current document counts as one of the kept.
        if i + 1 >= keep || total + bytes > max_bytes {
            let _ = std::fs::remove_dir_all(path);
        } else {
            total += bytes;
        }
    }
}

/// Starts document `to` with a copy of document `from`'s history ("save as" made it a
/// document of its own). Hard links where the disk allows: versions never change once
/// written.
pub fn fork_history(from: &str, to: &str) {
    for root in history_roots() {
        let (src, dst) = (root.join(from), root.join(to));
        if from.is_empty() || to.is_empty() || !src.is_dir() || dst.exists() {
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
            Ok(t) if t.is_dir() && depth > 0 => copy_tree(&from, &to, depth - 1),
            // A copy where a hard link cannot be made (another disk, FAT).
            Ok(t) if t.is_file() && std::fs::hard_link(&from, &to).is_err() => {
                let _ = std::fs::copy(&from, &to);
            }
            _ => {}
        }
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
    type Seen = std::collections::HashMap<
        std::path::PathBuf,
        (u64, std::time::SystemTime, std::sync::Arc<Version>),
    >;
    static READ: std::sync::OnceLock<std::sync::Mutex<Seen>> = std::sync::OnceLock::new();
    let mut read = READ
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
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

/// What changed from `old` to `new`, one line per change, by node id.
pub fn diff(old: &[PromptNode], new: &[PromptNode]) -> Vec<String> {
    let mut out = Vec::new();
    for n in new {
        let Some(o) = old.iter().find(|o| o.id == n.id) else {
            out.push(format!("+ '{}' ({})", n.title, n.mode.label()));
            continue;
        };
        let name = &n.title;
        if o.title != n.title {
            out.push(format!("~ '{}' → '{}': 제목", o.title, n.title));
        }
        if o.mode != n.mode {
            out.push(format!(
                "~ '{name}': 모드 {} → {}",
                o.mode.label(),
                n.mode.label()
            ));
        }
        if o.prompt != n.prompt {
            let (plus, minus) = line_changes(&o.prompt, &n.prompt);
            out.push(format!("~ '{name}': 프롬프트 +{plus}줄 −{minus}줄"));
        }
        if o.system != n.system {
            out.push(format!("~ '{name}': 시스템 지시"));
        }
        if o.provider != n.provider || o.model != n.model {
            let show = |p: Option<crate::store::Provider>, m: &Option<String>| {
                format!(
                    "{}{}",
                    p.map_or("설정", |p| p.short()),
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
            out.push(format!("~ '{name}': 연결"));
        }
        if o.enabled != n.enabled {
            out.push(format!(
                "~ '{name}': {}",
                if n.enabled { "켬" } else { "끔" }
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
            out.push(format!("~ '{name}': 세부 설정"));
        }
    }
    for o in old {
        if !new.iter().any(|n| n.id == o.id) {
            out.push(format!("− '{}' ({})", o.title, o.mode.label()));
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
        let d = diff(&old, &new);
        let back = of(&new, &[]).cards();
        assert_eq!(back.len(), 2, "a version reads back as cards");
        assert_eq!(back[0].prompt, new[0].prompt);
        assert!(d.iter().any(|l| l.contains("프롬프트 +2줄 −1줄")), "{d:?}");
        assert!(d.iter().any(|l| l.contains("AI 설정 → Claude")), "{d:?}");
        assert!(d.iter().any(|l| l.contains("'A': 연결")), "{d:?}");
        assert!(d.iter().any(|l| l.starts_with("+ 'C'")), "{d:?}");
        assert!(d.iter().any(|l| l.starts_with("− 'B'")), "{d:?}");
        assert!(diff(&old, &old).is_empty());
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
        prune_root(root.path(), "cur", 3, u64::MAX);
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
        prune_root(root.path(), "cur", 30, 25);
        assert_eq!(left(root.path()), ["cur", "d"]);
        // Copying a document's history keeps the original.
        copy_tree(&root.path().join("d"), &root.path().join("e"), 2);
        assert!(root.path().join("e").join("v.json").exists());
        assert!(root.path().join("d").join("v.json").exists());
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
        let d = diff(&plain, &errored);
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
