//! Ways back to a canvas: the files worked on last, the copies the app keeps by itself, a
//! file opened from the file manager, and a schedule that went by while the app was closed.

use crate::gui::{Icon, MenuRow, menu_section};
use crate::i18n::{Lang, t};
use crate::state::App;
use crate::theme::{Palette, subtle};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Files listed, and copies.
const FILES: usize = 8;
const COPIES: usize = 30;

/// The app's own file type, with the content of a `.json` one: what is opened from the file
/// manager by its type (every other program's data is `.json` too).
pub(crate) const EXTENSION: &str = "symphony";

/// What of all this a window has at hand.
#[derive(Default)]
pub(crate) struct Ways {
    pub(crate) copies_open: bool,
    copies: crate::state::Recent<Vec<Copy>>,
    pub(crate) missed: Option<crate::schedule::Missed>,
    looked: Option<Instant>,
    /// A canvas being packed with its files.
    pub(crate) packing: Option<crate::bundle::PathWatch>,
    /// The models of the server on this PC.
    pub(crate) models: crate::state::Recent<Vec<String>>,
    /// What Windows does with the app, read again now and then.
    #[cfg(windows)]
    windows: crate::state::Recent<(bool, bool)>,
}

/// One of the copies the app made by itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Copy {
    pub(crate) path: PathBuf,
    /// Unix seconds.
    at: u64,
    pub(crate) what: &'static str,
    pub(crate) nodes: usize,
    notes: usize,
    /// The first node's title.
    title: String,
}

/// Before another canvas took its place, and before a file was written over.
const REPLACED: &str = "다른 캔버스를 열기 전";
const BEFORE_SAVE: &str = "저장하기 전";

/// What `store::keep_aside` names a copy after, and what that is called.
const ASIDE: [(&str, &str); 3] = [
    ("unreadable", "읽지 못한 파일"),
    ("newer", "새 버전의 파일"),
    ("crashing", "앱이 꺼졌을 때의 캔버스"),
];

/// Whether `path` is a copy the app keeps: opened, it is a canvas with no file yet, or the
/// next save went into the copy.
pub(crate) fn is_copy(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(".bak") {
        return true;
    }
    let Some(store) = crate::store::store_path() else {
        return false;
    };
    // One saved again from here has a backup of its own: a document by now.
    let replaced = crate::store::replaced_dir().is_some_and(|d| path.parent() == Some(&d));
    if replaced {
        return !crate::store::backup_path(path).exists();
    }
    path.parent() == store.parent() && aside_name(&store, &name).is_some()
}

/// What the copy of the file at `path` called `name` was kept for.
fn aside_name(path: &Path, name: &str) -> Option<&'static str> {
    let stem = path.file_stem()?.to_str()?;
    let rest = name.strip_prefix(stem)?.strip_prefix('.')?;
    let (_, what) = ASIDE.iter().find(|(why, _)| rest.starts_with(why))?;
    Some(what)
}

/// The copies there are, the newest first: of the app's own file at `store` and of the
/// document at `doc`.
pub(crate) fn copies(store: &Path, replaced: &Path, doc: Option<&Path>) -> Vec<Copy> {
    let files = |dir: &Path| -> Vec<PathBuf> {
        let read = std::fs::read_dir(dir).into_iter().flatten().flatten();
        read.map(|e| e.path()).collect()
    };
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    };
    let mut found: Vec<(PathBuf, &'static str)> = files(replaced)
        .into_iter()
        .filter(|p| name(p).starts_with("replaced-") && name(p).ends_with(".json"))
        .map(|p| (p, REPLACED))
        .collect();
    if let Some(dir) = store.parent() {
        let its = files(dir).into_iter().filter_map(|p| {
            let n = name(&p);
            let what = aside_name(store, &n).filter(|_| n.ends_with(".json"))?;
            Some((p, what))
        });
        found.extend(its);
    }
    let of = [Some(store), doc].into_iter().flatten();
    found.extend(of.map(|p| (crate::store::backup_path(p), BEFORE_SAVE)));
    let mut out: Vec<Copy> = Vec::new();
    for (path, what) in found {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let at = meta.modified().ok();
        let at = at.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok());
        out.push(Copy {
            path,
            at: at.map_or(0, |d| d.as_secs()),
            what,
            nodes: 0,
            notes: 0,
            title: String::new(),
        });
    }
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.path.cmp(&a.path)));
    out.truncate(COPIES);
    out.iter_mut().for_each(Copy::look);
    out.retain(|c| c.nodes + c.notes > 0 || c.what == ASIDE[0].1);
    out
}

impl Copy {
    /// Reads what is in it, and no more of it than that.
    fn look(&mut self) {
        #[derive(serde::Deserialize, Default)]
        struct Titled {
            #[serde(default)]
            title: String,
        }
        #[derive(serde::Deserialize, Default)]
        struct Light {
            #[serde(default)]
            nodes: Vec<Titled>,
            #[serde(default)]
            notes: Vec<serde::de::IgnoredAny>,
        }
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return;
        };
        let doc: Light =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        (self.nodes, self.notes) = (doc.nodes.len(), doc.notes.len());
        let first = doc.nodes.into_iter().next();
        self.title = first.map(|n| n.title).unwrap_or_default();
    }

    /// `12-31 20:11 · nodes 12`, and the first of them.
    fn line(&self, lang: Lang) -> String {
        let when = chrono::DateTime::from_timestamp(self.at as i64, 0);
        let when = when.map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        });
        let nodes = t(lang, "노드 {n}개").replace("{n}", &self.nodes.to_string());
        let line = format!("{} · {nodes}", when.unwrap_or_default());
        if self.title.is_empty() {
            line
        } else {
            format!("{line} · {}", self.title)
        }
    }
}

// ── A file opened from outside ──────────────────────────────────

/// The canvas file named on the command line.
pub(crate) fn asked_file(args: &[String]) -> Option<PathBuf> {
    let of_ours = |p: &&String| {
        let ext = Path::new(p.as_str()).extension().unwrap_or_default();
        !p.starts_with("--")
            && (ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case(EXTENSION))
    };
    let path = args.iter().skip(1).find(of_ours)?;
    std::path::absolute(path).ok()
}

/// Said on the command line by the entry that starts the app with Windows.
pub(crate) const MINIMIZED: &str = "--minimized";

fn request_path() -> Option<PathBuf> {
    Some(crate::store::store_path()?.with_file_name("open-request.txt"))
}

/// Leaves the file to open to the copy of the app that already runs.
pub(crate) fn leave_request(file: &Path) {
    if let Some(at) = request_path() {
        let _ = std::fs::write(at, file.display().to_string());
    }
}

/// The file another start of the app was asked for, once.
fn take_request() -> Option<PathBuf> {
    /// One nobody came for is of a canvas asked for long ago.
    const OLD: Duration = Duration::from_secs(60);
    let at = request_path()?;
    let age = std::fs::metadata(&at).ok()?.modified().ok()?.elapsed();
    let text = std::fs::read_to_string(&at).ok()?;
    let _ = std::fs::remove_file(&at);
    let file = PathBuf::from(text.trim());
    (age.unwrap_or_default() < OLD && file.is_absolute()).then_some(file)
}

impl App {
    /// `path` is the document worked on now: first in the list.
    pub(crate) fn note_recent(&mut self, path: &Path) {
        let name = path.display().to_string();
        let files = &mut self.config.recent_docs;
        files.retain(|p| *p != name);
        files.insert(0, name);
        files.truncate(FILES + 1);
    }

    /// Opens a file named from outside the app.
    pub(crate) fn open_asked(&mut self, path: PathBuf) {
        if Path::new(&self.config.doc_path) == path {
            self.status = t(self.config.lang, "이미 열려 있는 문서입니다.").to_string();
        } else {
            self.request_open(path);
        }
    }

    /// Looks for a file another start of the app was asked to open.
    pub(crate) fn poll_asked(&mut self) {
        const EVERY: Duration = Duration::from_millis(500);
        if self.ways.looked.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.ways.looked = Some(Instant::now());
        if let Some(path) = take_request() {
            self.open_asked(path);
        }
    }

    /// The files worked on last, but for the one open now.
    pub(crate) fn recent_rows(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let open = self.config.doc_path.clone();
        let others = self.config.recent_docs.iter().filter(|p| **p != open);
        let files: Vec<String> = others.take(FILES).cloned().collect();
        if files.is_empty() {
            return;
        }
        menu_section(ui, t(lang, "최근 파일"));
        for file in files {
            let path = Path::new(&file);
            let folder = path.parent().and_then(Path::file_name);
            let folder = folder.unwrap_or_default().to_string_lossy();
            let row = MenuRow::new(Icon::Open, &crate::state::doc_name(path))
                .value(&folder)
                .tip(&file)
                .show(ui, pal);
            if row.clicked() {
                // Looked at only now: a folder on a server that is away holds each look up.
                if path.exists() {
                    self.request_open(path.to_path_buf());
                } else {
                    self.config.recent_docs.retain(|p| *p != file);
                    self.mark_app_changed();
                    self.status =
                        t(lang, "파일이 없어 목록에서 뺐습니다: {path}").replace("{path}", &file);
                }
            }
            row.context_menu(|ui| {
                if ui.button(t(lang, "목록에서 빼기")).clicked() {
                    self.config.recent_docs.retain(|p| *p != file);
                    self.mark_app_changed();
                    ui.close();
                }
            });
        }
    }

    /// The copies the app keeps by itself, in one place.
    pub(crate) fn copy_rows(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let open = self.ways.copies_open;
        let row = MenuRow::new(Icon::Clock, t(lang, "복구용 사본"))
            .value(if open { "−" } else { "›" })
            .tip(t(
                lang,
                "다른 캔버스를 열거나 저장하기 전, 파일을 읽지 못했을 때 앱이 남겨 둔 사본입니다. 열면 저장하지 않은 새 문서가 됩니다",
            ))
            .open(open)
            .show(ui, pal);
        if row.clicked() {
            self.ways.copies_open = !open;
        }
        if !open {
            return;
        }
        let (Some(store), Some(replaced)) =
            (crate::store::store_path(), crate::store::replaced_dir())
        else {
            return;
        };
        let doc = self.config.doc_path.clone();
        let of = doc.clone();
        let every = Duration::from_secs(5);
        let found = self.ways.copies.aside(&doc, every, ui.ctx(), move || {
            let doc = (!of.is_empty()).then(|| Path::new(&of));
            copies(&store, &replaced, doc)
        });
        let Some(found) = found else {
            ui.spinner();
            return;
        };
        if found.is_empty() {
            ui.label(subtle(t(lang, "아직 남겨 둔 사본이 없습니다.")));
        }
        for copy in found.iter() {
            let line = copy.line(lang);
            let row = ui.add(egui::Button::new(&line).truncate());
            let row =
                row.on_hover_text(format!("{} · {}", t(lang, copy.what), copy.path.display()));
            if row.clicked() {
                self.request_open(copy.path.clone());
            }
        }
    }

    /// Notes whether the schedule went by while the app was closed: `seen` is when the app
    /// last wrote its file.
    pub(crate) fn look_for_missed(&mut self, seen: Option<std::time::SystemTime>) {
        let now = chrono::Local::now();
        let missed = seen.and_then(|at| self.config.schedule.missed(at.into(), now));
        if let Some(missed) = &missed {
            let note = missed.words(self.config.lang);
            self.status = format!("{note} · {}", self.status);
        }
        self.ways.missed = missed;
    }

    /// What of the schedule was missed, with a way to run now.
    pub(crate) fn missed_row(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.config.lang;
        let Some(missed) = &self.ways.missed else {
            return;
        };
        let words = missed.words(lang);
        let row = MenuRow::new(Icon::Warn, &words)
            .tip(t(
                lang,
                "앱이 꺼져 있는 동안 지나간 예약입니다. 앱이 켜져 있어야 예약이 실행됩니다",
            ))
            .warn()
            .show(ui, pal);
        let mut done = row.clicked();
        ui.horizontal(|ui| {
            if ui.button(t(lang, "지금 실행")).clicked() {
                done = true;
                self.run_batch();
            }
            done |= ui.button(t(lang, "넘어가기")).clicked();
        });
        if done {
            self.ways.missed = None;
        }
    }

    /// What Windows does with the app: opens its files, and starts it.
    #[cfg(windows)]
    pub(crate) fn windows_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let every = Duration::from_secs(3);
        let is = *self.ways.windows.get("", every, crate::shellreg::state);
        let (mut files, mut start) = is;
        ui.add_space(6.0);
        ui.label(crate::theme::section_title(t(lang, "Windows와 함께 쓰기")));
        ui.checkbox(&mut files, t(lang, "캔버스 파일(.symphony)을 두 번 눌러 열기"))
            .on_hover_text(t(
                lang,
                "탐색기에서 .symphony 파일을 두 번 누르면 이 앱이 엽니다. 켜 두면 새 문서를 .symphony로 저장합니다. .json 파일은 오른쪽 단추 → 연결 프로그램에서 이 앱을 고를 수 있습니다.",
            ));
        ui.checkbox(&mut start, t(lang, "Windows가 시작될 때 함께 시작"))
            .on_hover_text(t(
                lang,
                "로그인하면 앱이 최소화된 채 켜져 예약과 파일 감시가 이어집니다.",
            ));
        if (files, start) == is {
            return;
        }
        let set = if files != is.0 {
            crate::shellreg::open_files(files)
        } else {
            crate::shellreg::start_with_windows(start)
        };
        self.ways.windows = Default::default();
        self.status = match set {
            Ok(()) => t(lang, "Windows 설정을 바꿨습니다.").to_string(),
            Err(e) => t(lang, "Windows 설정을 바꾸지 못했습니다: {e}").replace("{e}", &e),
        };
    }

    /// The type a new document is saved as: the app's own where Windows opens that with it.
    pub(crate) fn new_doc_name(&mut self) -> String {
        #[cfg(all(windows, not(test)))]
        if self
            .ways
            .windows
            .get("", Duration::from_secs(3), crate::shellreg::state)
            .0
        {
            return format!("symphony-canvas.{EXTENSION}");
        }
        "symphony-canvas.json".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canvas_named_on_the_command_line_is_found() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let found = asked_file(&args(&["app.exe", MINIMIZED, "a b.SYMPHONY"])).unwrap();
        assert!(found.is_absolute() && found.ends_with("a b.SYMPHONY"));
        assert!(asked_file(&args(&["app.exe", "x.json"])).is_some());
        for none in [
            &["app.exe"][..],
            &["app.exe", "--x.json"],
            &["x.json"],
            &["a", "b.exe"],
        ] {
            assert_eq!(asked_file(&args(none)), None, "{none:?}");
        }
    }

    #[test]
    fn the_copies_of_a_canvas_are_found_in_one_list() {
        let dir = std::env::temp_dir().join(format!("symphony-copies-{}", std::process::id()));
        let replaced = dir.join("app-replaced");
        std::fs::create_dir_all(&replaced).unwrap();
        let store = dir.join("app.json");
        let doc = dir.join("work.symphony");
        let canvas = r#"{"nodes":[{"title":"첫 노드"},{"title":"b"}],"notes":[{}]}"#;
        let write = |p: &Path, text: &str| std::fs::write(p, text).unwrap();
        write(&store, canvas);
        write(&crate::store::backup_path(&store), canvas);
        write(&crate::store::backup_path(&doc), r#"{"notes":[{}]}"#);
        write(&replaced.join("replaced-1.json"), canvas);
        write(&replaced.join("other.json"), canvas);
        write(&dir.join("app.unreadable-1.json"), "{ broken");
        write(&dir.join("app.newer-1.json"), canvas);
        // With nothing in it there is nothing to go back to.
        write(&dir.join("app.crashing-1.json"), "{}");
        let found = copies(&store, &replaced, Some(&doc));
        let mut what: Vec<&str> = found.iter().map(|c| c.what).collect();
        what.sort_unstable();
        let mut want = [REPLACED, BEFORE_SAVE, BEFORE_SAVE, ASIDE[0].1, ASIDE[1].1];
        want.sort_unstable();
        assert_eq!(what, want);
        let one = found.iter().find(|c| c.what == REPLACED).unwrap();
        assert_eq!(
            (one.nodes, one.notes, one.title.as_str()),
            (2, 1, "첫 노드")
        );
        assert!(one.line(Lang::Ko).ends_with("노드 2개 · 첫 노드"));
        // The backup of one type is not that of the other.
        assert_eq!(
            crate::store::backup_path(&doc).file_name().unwrap(),
            "work.symphony.bak"
        );
        assert!(is_copy(&crate::store::backup_path(&doc)) && !is_copy(&doc));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A kept copy opens as a canvas with no file. Once a document was saved over it, it is
    /// that document's file.
    #[test]
    fn a_kept_copy_saved_again_is_a_document() {
        let dir = crate::store::replaced_dir().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("replaced-1.json");
        std::fs::write(&copy, "{}").unwrap();
        assert!(is_copy(&copy));
        std::fs::write(crate::store::backup_path(&copy), "{}").unwrap();
        assert!(!is_copy(&copy));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
