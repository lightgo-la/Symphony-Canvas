//! Made pictures and sounds nothing uses any more. Every run makes a new file, and the
//! folder only grew (12-24, B5): settings show its size, and what no canvas, version or run
//! record names can go to the recycle bin.
//!
//! A file counts as used when its name stands anywhere in the app's own folder (the saved
//! canvas, versions, run records, kept conversations) or in a document file the app knows.
//! Names carry the time in milliseconds and a number, or a hash of the picture: finding one
//! by chance is not a thing that happens. A document moved where the app cannot know of it
//! is the one case it misses, so nothing is deleted: it goes to the recycle bin.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};

use eframe::egui;

use crate::i18n::{Lang, t};
use crate::theme::{section_title, subtle};

/// A file younger than this is left alone: a job may have written it and its card not
/// know yet, or the app's second window may.
const YOUNG: Duration = Duration::from_secs(24 * 3600);

/// Largest text file read while looking for names.
const MAX_TEXT: u64 = 512 * 1024 * 1024;

/// Files, and how many bytes they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Amount {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
}

impl Amount {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }

    /// "12개 · 34.5 MB".
    pub(crate) fn text(self, lang: Lang) -> String {
        let n = t(lang, "{n}개").replace("{n}", &self.files.to_string());
        format!("{n} · {}", size_text(self.bytes))
    }
}

/// `bytes` for people: "812 KB", "34.5 MB", "1.2 GB".
pub(crate) fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1024.0 * 1024.0 {
        format!("{} KB", bytes.div_ceil(1024))
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0)
    }
}

/// What looking for unused files found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Found {
    /// Everything in the folders.
    pub(crate) all: Amount,
    /// Files no canvas, version or record names, with their sizes.
    pub(crate) unused: Vec<(PathBuf, u64)>,
    /// Documents and records that could not be read (a drive not connected): what they use
    /// is not known.
    pub(crate) unread: Vec<String>,
}

impl Found {
    pub(crate) fn spare(&self) -> Amount {
        let mut sum = Amount::default();
        for (_, bytes) in &self.unused {
            sum.add(*bytes);
        }
        sum
    }
}

enum Step {
    /// Nothing asked yet.
    Rest,
    Looking(mpsc::Receiver<Found>),
    Found(Found),
    Moving(mpsc::Receiver<(Amount, Vec<String>)>),
    /// Moved, and why some were not.
    Done(Amount, Vec<String>),
}

/// The settings page's part about made pictures and sounds.
pub(crate) struct Tidy {
    step: Step,
    /// Size of the folders, measured when the page is opened.
    size: Option<Amount>,
    measuring: Option<mpsc::Receiver<Amount>>,
}

impl Default for Tidy {
    fn default() -> Self {
        Self {
            step: Step::Rest,
            size: None,
            measuring: None,
        }
    }
}

/// The folders the app keeps made and placed pictures and sounds in.
fn folders() -> Vec<PathBuf> {
    let mut out = vec![crate::media::media_dir()];
    out.extend(crate::canvasimage::images_dir());
    out
}

/// The files directly in `dirs`: path, length, when written.
fn files_in(dirs: &[PathBuf]) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file()
                .then(|| (e.path(), meta.len(), meta.modified().ok()))
        })
        .collect()
}

fn measure(dirs: &[PathBuf]) -> Amount {
    let mut sum = Amount::default();
    for (_, bytes, _) in files_in(dirs) {
        sum.add(bytes);
    }
    sum
}

/// Every file under `root` but those in `skip`. A folder that cannot be read, or that is a
/// link to one elsewhere, goes into `unread`: what it names is not known, and was not told
/// (12-24).
fn files_under(root: &Path, skip: &[PathBuf], out: &mut Vec<PathBuf>, unread: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        unread.push(root.display().to_string());
        return;
    };
    for e in entries {
        let Ok((path, kind)) = e.and_then(|e| Ok((e.path(), e.file_type()?))) else {
            unread.push(root.display().to_string());
            continue;
        };
        if skip.contains(&path) {
            continue;
        }
        if kind.is_dir() {
            files_under(&path, skip, out, unread);
        } else if kind.is_file() || std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            out.push(path);
        } else {
            unread.push(path.display().to_string());
        }
    }
}

/// A letter of a made file's name (`node3_1766500000000_0.png`).
fn of_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Takes from `left` every name that stands in `text`. Names are looked up, not searched
/// for one by one: a thousand names in a hundred megabytes of records would take minutes.
fn strike(left: &mut HashSet<Vec<u8>>, text: &[u8]) {
    for word in text.split(|b| !of_name(*b)) {
        // Every name has its extension; most words have no dot.
        if left.is_empty() || !word.contains(&b'.') {
            continue;
        }
        // The full stop of the sentence it stands in is not the name's.
        let end = word.iter().rposition(u8::is_ascii_alphanumeric);
        let bare = &word[..end.map_or(0, |i| i + 1)];
        // In JSON a line break is `\n`: its letter runs into the name after it.
        let after_break = bare
            .strip_prefix(b"n")
            .or(bare.strip_prefix(b"r"))
            .or(bare.strip_prefix(b"t"));
        for name in [Some(word), Some(bare), after_break].into_iter().flatten() {
            left.remove(name);
        }
    }
}

/// What is looked through: the app's folder, the documents it knows, and texts that are in
/// memory only (the canvas now, its undo steps).
pub(crate) struct Places {
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) app: Option<PathBuf>,
    pub(crate) docs: Vec<PathBuf>,
    pub(crate) texts: Vec<Arc<str>>,
    pub(crate) now: SystemTime,
}

/// The files of `at.dirs` no text names. One whose name has a character outside plain
/// letters is never listed: it is not one this app gave.
pub(crate) fn look(at: &Places) -> Found {
    let files = files_in(&at.dirs);
    let mut found = Found::default();
    let mut left: HashSet<Vec<u8>> = HashSet::new();
    for (path, bytes, when) in &files {
        found.all.add(*bytes);
        let old = when.is_some_and(|w| at.now.duration_since(w).is_ok_and(|d| d > YOUNG));
        let name = path.file_name().and_then(|n| n.to_str());
        if let Some(name) = name.filter(|n| old && n.contains('.') && n.bytes().all(of_name)) {
            left.insert(name.as_bytes().to_vec());
        }
    }
    for text in &at.texts {
        strike(&mut left, text.as_bytes());
    }
    let mut read = Vec::new();
    if let Some(app) = &at.app {
        files_under(app, &at.dirs, &mut read, &mut found.unread);
    }
    read.extend(at.docs.iter().cloned());
    for path in read {
        if left.is_empty() {
            break;
        }
        let text = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= MAX_TEXT)
            .and_then(|_| std::fs::read(&path).ok());
        match text {
            Some(text) => strike(&mut left, &text),
            None => found.unread.push(path.display().to_string()),
        }
    }
    found.unused = files
        .into_iter()
        .filter(|(path, _, _)| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| left.contains(n.as_bytes()))
        })
        .map(|(path, bytes, _)| (path, bytes))
        .collect();
    found.unused.sort();
    found
}

/// Those of `files` that nothing names now either. Between finding and moving, a file can
/// be put on a card, or an undo can bring back the card that shows it (12-24).
fn still_unused(files: &[(PathBuf, u64)], now: &Places) -> Vec<(PathBuf, u64)> {
    let now: HashSet<(PathBuf, u64)> = look(now).unused.into_iter().collect();
    files.iter().filter(|f| now.contains(*f)).cloned().collect()
}

/// Puts `files` into the recycle bin; those that would not go, with why.
fn move_out(files: &[(PathBuf, u64)]) -> (Amount, Vec<String>) {
    let mut moved = Amount::default();
    let mut failed = Vec::new();
    for (path, bytes) in files {
        match to_trash(path) {
            Ok(()) => moved.add(*bytes),
            Err(e) => failed.push(format!("{}: {e}", path.display())),
        }
    }
    (moved, failed)
}

/// Moves a file to this system's recycle bin.
#[cfg(all(windows, not(test)))]
fn to_trash(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };
    // A list of names, ended by an empty one.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    // SAFETY: a plain struct of numbers and pointers; zero is "none" for each.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // Asks before anything that cannot go to the bin (a drive without one) is lost.
    op.fFlags =
        (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING)
            as u16;
    // SAFETY: `op` and the list it points to live through the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("휴지통으로 옮기지 못했습니다 (코드 {code})"));
    }
    if op.fAnyOperationsAborted != 0 || path.exists() {
        return Err("휴지통으로 옮기지 않았습니다".to_string());
    }
    Ok(())
}

/// `~/.Trash` on macOS, the desktop's trash on Linux (with the note that lets it go back).
#[cfg(all(unix, not(test)))]
fn to_trash(path: &Path) -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME 폴더를 알 수 없습니다")?;
    let home = PathBuf::from(home);
    let name = path.file_name().ok_or("파일 이름이 없습니다")?;
    let into = if cfg!(target_os = "macos") {
        home.join(".Trash")
    } else {
        let trash = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"))
            .join("Trash");
        let info = trash.join("info");
        std::fs::create_dir_all(&info).map_err(|e| e.to_string())?;
        let from = path
            .display()
            .to_string()
            .split('/')
            .map(crate::media::url_encode)
            .collect::<Vec<_>>()
            .join("/");
        let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
        let note = format!("[Trash Info]\nPath={from}\nDeletionDate={when}\n");
        let mut file = name.to_os_string();
        file.push(".trashinfo");
        std::fs::write(info.join(file), note).map_err(|e| e.to_string())?;
        trash.join("files")
    };
    std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
    let to = into.join(name);
    if to.exists() {
        return Err("휴지통에 같은 이름의 파일이 있습니다".to_string());
    }
    std::fs::rename(path, &to).map_err(|e| e.to_string())
}

/// Tests have a bin of their own, beside the file's folder: the person's is not theirs.
#[cfg(test)]
fn to_trash(path: &Path) -> Result<(), String> {
    let folder = path.parent().ok_or("no folder")?;
    let bin = folder.with_file_name("test-trash");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    std::fs::rename(path, bin.join(path.file_name().ok_or("no name")?)).map_err(|e| e.to_string())
}

/// Runs `job` on a thread of its own; the window hears of its end by itself.
fn aside<T: Send + 'static>(
    ctx: &egui::Context,
    job: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    crate::aside::spawn("tidy", move || {
        let _ = tx.send(job());
        ctx.request_repaint();
    });
    rx
}

impl crate::state::App {
    /// Where the app looks for names of made files: its folder, the documents it knows, and
    /// what only this window holds.
    pub(crate) fn tidy_places(&self) -> Places {
        let app = crate::store::store_path().and_then(|p| p.parent().map(Path::to_path_buf));
        let mut docs: Vec<PathBuf> = std::iter::once(self.config.doc_path.as_str())
            .chain(self.config.own_docs.iter().map(|(p, _)| p.as_str()))
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .chain(crate::versions::known_files())
            .collect();
        // A canvas run as a node is a document too.
        let vars = self.active_vars();
        docs.extend(
            self.nodes
                .iter()
                .filter(|n| n.mode == crate::node::NodeMode::SubCanvas)
                .filter_map(|n| crate::runctl::fill_vars(&n.prompt, &vars).ok())
                .map(|p| crate::store::canvas_path(&p))
                .filter(|p| p.is_absolute()),
        );
        docs.sort();
        docs.dedup();
        // One that was deleted uses nothing; one on a drive not connected now is not known.
        docs.retain(|p| p.exists() || crate::versions::out_of_reach(p));
        let mut texts: Vec<Arc<str>> = vec![
            serde_json::to_string(&self.snapshot())
                .unwrap_or_default()
                .into(),
        ];
        // Undone, a card deleted since comes back with its picture. Steps share the texts
        // that did not change: each is read once.
        let mut seen = HashSet::new();
        let mut notes = &self.notes;
        for step in self.undo.iter().chain(self.redo.iter()) {
            step.nodes.texts_into(&mut seen, &mut texts);
            if step.notes != *notes {
                notes = &step.notes;
                texts.push(serde_json::to_string(notes).unwrap_or_default().into());
            }
        }
        Places {
            dirs: folders(),
            app,
            docs,
            texts,
            now: SystemTime::now(),
        }
    }

    /// Settings: what made pictures and sounds take, and clearing out what nothing uses.
    pub(crate) fn settings_made_files(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "만든 그림과 소리")));
        if self.tidy.size.is_none() && self.tidy.measuring.is_none() {
            self.tidy.measuring = Some(aside(ui.ctx(), || measure(&folders())));
        }
        if let Some(rx) = &self.tidy.measuring {
            match rx.try_recv() {
                Ok(size) => {
                    self.tidy.size = Some(size);
                    self.tidy.measuring = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.tidy.measuring = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let gone = |e| matches!(e, mpsc::TryRecvError::Disconnected);
        match &self.tidy.step {
            Step::Looking(rx) => match rx.try_recv() {
                Ok(found) => {
                    self.tidy.size = Some(found.all);
                    self.tidy.step = Step::Found(found);
                }
                Err(e) if gone(e) => self.tidy.step = Step::Rest,
                Err(_) => {}
            },
            Step::Moving(rx) => match rx.try_recv() {
                Ok((moved, failed)) => {
                    self.tidy.size = None;
                    self.tidy.step = Step::Done(moved, failed);
                }
                Err(e) if gone(e) => self.tidy.step = Step::Rest,
                Err(_) => {}
            },
            _ => {}
        }
        let busy = matches!(self.tidy.step, Step::Looking(_) | Step::Moving(_));
        ui.horizontal_wrapped(|ui| {
            ui.label(subtle(match self.tidy.size {
                Some(size) => size.text(lang),
                None => "…".to_string(),
            }));
            if ui.button(t(lang, "폴더 열기")).clicked() {
                let dir = crate::media::media_dir();
                let _ = std::fs::create_dir_all(&dir);
                crate::gui::open_external(&dir);
            }
            let find = egui::Button::new(t(lang, "쓰지 않는 파일 찾기"));
            if ui.add_enabled(!busy, find).clicked() {
                let places = self.tidy_places();
                self.tidy.step = Step::Looking(aside(ui.ctx(), move || look(&places)));
            }
            if busy {
                ui.spinner();
            }
        });
        ui.label(subtle(t(
            lang,
            "실행할 때마다 새 파일을 만들어 이 PC에 둡니다. 저장한 캔버스, 판 이력, 실행 기록 어디에도 나오지 않는 파일만 찾습니다.",
        )));
        let mut next = None;
        match &self.tidy.step {
            Step::Found(found) if found.unused.is_empty() => {
                ui.label(t(lang, "쓰지 않는 파일이 없습니다."));
            }
            Step::Found(found) => {
                ui.label(
                    t(lang, "쓰지 않는 파일: {what}").replace("{what}", &found.spare().text(lang)),
                );
                if !found.unread.is_empty() {
                    let names: Vec<&str> = found.unread.iter().map(String::as_str).collect();
                    ui.label(
                        t(
                            lang,
                            "읽지 못한 파일이 있어, 거기서 쓰는 그림도 들어 있을 수 있습니다: {names}",
                        )
                        .replace("{names}", &crate::state::some_names(&names)),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t(lang, "휴지통으로 옮기기")).clicked() {
                        let files = found.unused.clone();
                        let now = self.tidy_places();
                        next = Some(Step::Moving(aside(ui.ctx(), move || {
                            move_out(&still_unused(&files, &now))
                        })));
                    }
                    if ui.button(t(lang, "그대로 두기")).clicked() {
                        next = Some(Step::Rest);
                    }
                });
                ui.label(subtle(t(
                    lang,
                    "앱이 모르는 곳으로 옮긴 캔버스 파일이 쓰는 그림은 가려내지 못합니다. 필요하면 휴지통에서 되살리세요.",
                )));
            }
            Step::Done(moved, failed) => {
                ui.label(
                    t(lang, "휴지통으로 옮겼습니다: {what}").replace("{what}", &moved.text(lang)),
                );
                if !failed.is_empty() {
                    let names: Vec<&str> = failed.iter().map(String::as_str).collect();
                    ui.label(
                        t(lang, "옮기지 못한 파일: {names}")
                            .replace("{names}", &crate::state::some_names(&names)),
                    );
                }
            }
            Step::Rest | Step::Looking(_) | Step::Moving(_) => {}
        }
        if let Some(step) = next {
            self.tidy.step = step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old(path: &Path, text: &[u8]) {
        std::fs::write(path, text).unwrap();
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - 2 * YOUNG).unwrap();
    }

    /// A file a card, a document, a version or a record names stays; one nothing names, and
    /// only that, is found. One just made is left alone.
    #[test]
    fn only_what_nothing_names_is_found() {
        let app = crate::store::TestDir::new("pc_tidy_app");
        let docs = crate::store::TestDir::new("pc_tidy_docs");
        let media = app.path().join("media");
        let runs = app.path().join("x-runs");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(runs.join("deep")).unwrap();
        for n in ["card", "doc", "version", "record", "spare", "sentence"] {
            old(&media.join(format!("node1_17664{n}.png")), b"12345");
        }
        // Another name that begins the same, and one that only ends the same.
        old(&media.join("node1_17664card.png.png"), b"1");
        old(&media.join("1_17664card.png"), b"1");
        std::fs::write(media.join("node1_new.png"), b"123").unwrap();
        old(&media.join("그림.png"), b"123");
        let doc = docs.path().join("a.json");
        std::fs::write(
            &doc,
            br#"{"image_path":"C:\\a\\media\\node1_17664doc.png"}"#,
        )
        .unwrap();
        std::fs::write(app.path().join("save.json"), "node1_17664version.png").unwrap();
        std::fs::write(
            runs.join("deep").join("run-1.json"),
            "\\nnode1_17664record.png\\n",
        )
        .unwrap();
        let places = Places {
            dirs: vec![media.clone()],
            app: Some(app.path().to_path_buf()),
            docs: vec![doc, docs.path().join("gone.json")],
            texts: vec![
                "/m/node1_17664card.png".into(),
                "보세요: node1_17664sentence.png.".into(),
            ],
            now: SystemTime::now(),
        };
        let found = look(&places);
        let names: Vec<String> = found
            .unused
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "1_17664card.png",
                "node1_17664card.png.png",
                "node1_17664spare.png"
            ]
        );
        assert_eq!(found.all.files, 10);
        assert_eq!(found.unread.len(), 1, "the document not there is told");
        assert_eq!(found.spare(), Amount { files: 3, bytes: 7 });
        // One put on a card since it was found does not go.
        let now = |text: &str| Places {
            dirs: vec![media.clone()],
            app: Some(app.path().to_path_buf()),
            docs: vec![docs.path().join("a.json")],
            texts: vec![
                text.into(),
                "node1_17664card.png node1_17664sentence.png".into(),
            ],
            now: SystemTime::now(),
        };
        let left = still_unused(&found.unused, &now("node1_17664spare.png"));
        assert_eq!(left.len(), 2, "{left:?}");
        assert_eq!(still_unused(&found.unused, &now("")), found.unused);
        // Only those go, and to the bin.
        let (moved, failed) = move_out(&found.unused);
        assert_eq!((moved, failed), (found.spare(), vec![]));
        assert!(!media.join("node1_17664spare.png").exists());
        assert!(media.join("node1_17664card.png").exists());
        assert!(app.path().join("test-trash/node1_17664spare.png").exists());
    }

    /// A folder of the app's that leads elsewhere is not looked into, and that is told.
    #[cfg(windows)]
    #[test]
    fn a_folder_that_is_a_link_is_told() {
        let app = crate::store::TestDir::new("pc_tidy_link");
        let away = crate::store::TestDir::new("pc_tidy_away");
        std::fs::write(away.path().join("run.json"), "node1_1.png").unwrap();
        let link = app.path().join("runs");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, away.path()])
            .output()
            .unwrap();
        assert!(made.status.success(), "setup: {made:?}");
        std::fs::write(app.path().join("a.json"), "x").unwrap();
        let (mut files, mut unread) = (Vec::new(), Vec::new());
        files_under(app.path(), &[], &mut files, &mut unread);
        // The link alone: what it leads to stays.
        std::fs::remove_dir(&link).unwrap();
        assert_eq!(files, [app.path().join("a.json")]);
        assert_eq!(unread, [link.display().to_string()]);
        assert!(away.path().join("run.json").exists());
        let gone = app.path().join("not there");
        files_under(&gone, &[], &mut files, &mut unread);
        assert_eq!(unread.len(), 2);
    }

    #[test]
    fn sizes_read_as_people_write_them() {
        for (bytes, want) in [
            (0, "0 KB"),
            (1, "1 KB"),
            (1024 * 1024 - 1, "1024 KB"),
            (1024 * 1024, "1.0 MB"),
            (5 * 1024 * 1024 * 1024 / 2, "2.5 GB"),
        ] {
            assert_eq!(size_text(bytes), want);
        }
    }

    /// A thousand names in some 10 MB of records take a moment, not minutes.
    #[test]
    fn many_names_in_long_records_are_looked_up_not_searched() {
        let mut left: HashSet<Vec<u8>> = (0..1000)
            .map(|i| format!("node{i}_1766{i:09}_1.png").into_bytes())
            .collect();
        let mut text = "본문 word, v1.2 another; ".repeat(400_000).into_bytes();
        text.extend(b"\"C:\\\\x\\\\node7_1766000000007_1.png\"");
        let started = std::time::Instant::now();
        strike(&mut left, &text);
        assert_eq!(left.len(), 999);
        assert!(started.elapsed() < Duration::from_secs(30));
    }
}
