//! Native file dialogs, each on a thread of its own.
//!
//! A dialog can sit open for minutes. On the UI thread that stopped everything polled there:
//! running jobs, schedules and autosave. The picked paths come back through a channel and are
//! used in the frame they arrive.

#[cfg(test)]
use crate::teststubs::rfd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;

use crate::i18n::{Lang, t};
use crate::state::App;
use crate::store::export_to;

/// What the picked paths are for. Also says which dialog to show.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FileFor {
    OpenCanvas,
    ExportCanvas,
    /// The same with the files it uses, in one .zip.
    ExportBundle,
    /// "Save as": the picked file becomes the document's file. Holds the suggested name.
    SaveAs(String),
    /// The confirm window's "save and start new".
    SaveThenNew,
    /// The open confirm's "save and open": the file to open once saved.
    SaveThenOpen(PathBuf),
    SaveResults,
    /// The results as one picture.
    SaveResultImage,
    /// The canvas as a picture: the view as it is, or (true) fitted to all of it. Holds
    /// the suggested file name.
    SaveCanvasImage(bool, String),
    /// An AI answer of the live results (its id), as any kind of file or only one.
    SaveAiAnswer(u64, crate::liveai::SaveAs),
    CardImage(usize),
    /// A picture for the canvas: its top left at this canvas point, else the view's center.
    CanvasImage(Option<[f32; 2]>),
    /// Recordings for the canvas, as a speech-to-text node at this canvas point (else a free
    /// spot), and (true) a prompt that analyzes what it hears.
    CanvasVoice(Option<[f32; 2]>, bool),
    /// A new picture for this picture note.
    NoteImage(usize),
    /// This table note as a CSV or Excel file. Holds the suggested file name.
    SaveTable(usize, crate::tables::TableFile, String),
    /// A CSV or Excel file as a new table: its top left at this canvas point, else the
    /// view's center.
    ImportTable(Option<[f32; 2]>),
    AttachFiles(usize),
    /// A company form for this save node (by id).
    FormFile(usize),
    SkillDir,
    FileNodeDir,
    /// A folder for the knowledge base of this name. By name, not by place in the list:
    /// the window stays usable while the dialog is open, and a base removed meanwhile
    /// sent the folder to the one after it.
    KnowledgeDir(String),
    /// The dataset of the evaluation suite of this name (by name, as above).
    SuiteData(String),
    /// Files a question of the desktop widget takes along.
    WidgetFiles,
    ImportBlueprint,
    /// Holds the suggested file name.
    ExportBlueprint(String),
}

/// The main window's handle, as a number a dialog thread can take.
pub(crate) fn parent_of(frame: &eframe::Frame) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// A window by its handle, for `set_parent` on the dialog's own thread.
pub(crate) struct Parent(std::num::NonZeroIsize);

impl Parent {
    #[cfg_attr(any(not(windows), test), allow(dead_code))]
    pub(crate) fn of(window: isize) -> Option<Self> {
        std::num::NonZeroIsize::new(window).map(Self)
    }
}

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let raw = raw_window_handle::Win32WindowHandle::new(self.0);
        // SAFETY: the handle is only given to the system dialog as its owner window. An HWND
        // is a system id, not memory: if the main window is gone first, the system treats
        // it as an invalid owner, it is never dereferenced here.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for Parent {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

impl FileFor {
    fn show(&self, lang: Lang, dir: Option<PathBuf>, parent: Option<isize>) -> Vec<PathBuf> {
        let parent = parent.and_then(std::num::NonZeroIsize::new).map(Parent);
        // Opens where the last file was picked, not in the system's default folder, and on
        // top of the main window.
        let new = || {
            let d = match &dir {
                Some(d) => rfd::FileDialog::new().set_directory(d),
                None => rfd::FileDialog::new(),
            };
            match &parent {
                Some(p) => d.set_parent(p),
                None => d,
            }
        };
        let json = || new().add_filter("JSON", &["json"]);
        let ours = crate::recent::EXTENSION;
        let picked = match self {
            Self::OpenCanvas => new()
                .add_filter("Symphony Canvas", &[ours, "json", "zip"])
                .pick_file(),
            Self::ImportBlueprint => json().pick_file(),
            Self::ExportCanvas | Self::SaveThenNew | Self::SaveThenOpen(_) => {
                json().set_file_name("symphony-canvas.json").save_file()
            }
            Self::ExportBundle => new()
                .add_filter("ZIP", &["zip"])
                .set_file_name("symphony-canvas.zip")
                .save_file(),
            Self::SaveAs(name) => {
                // The type it has first: the dialog adds that to a name typed without one.
                let mut types = [("Symphony Canvas", ours), ("JSON", "json")];
                if !name.ends_with(ours) {
                    types.reverse();
                }
                let dialog = new().set_file_name(name.clone());
                let dialog = types
                    .iter()
                    .fold(dialog, |d, (label, ext)| d.add_filter(*label, &[*ext]));
                dialog.save_file()
            }
            Self::ExportBlueprint(name) => json().set_file_name(name.clone()).save_file(),
            Self::SaveResults => new()
                .add_filter("Markdown", &["md"])
                .add_filter("Text", &["txt"])
                .add_filter("CSV", &["csv"])
                .add_filter("JSON", &["json"])
                .add_filter("PNG", &["png"])
                .set_file_name("symphony-result.md")
                .save_file(),
            Self::SaveTable(_, crate::tables::TableFile::Csv, name) => new()
                .add_filter("CSV", &["csv"])
                .set_file_name(name.clone())
                .save_file(),
            Self::SaveTable(_, crate::tables::TableFile::Xlsx, name) => new()
                .add_filter("Excel", &["xlsx"])
                .set_file_name(name.clone())
                .save_file(),
            Self::ImportTable(_) => new()
                .add_filter(t(lang, "표 파일"), &["csv", "tsv", "txt", "xlsx"])
                .pick_file(),
            Self::SaveResultImage => new()
                .add_filter("PNG", &["png"])
                .set_file_name("symphony-result.png")
                .save_file(),
            Self::SaveCanvasImage(_, name) => new()
                .add_filter("PNG", &["png"])
                .add_filter("JPEG", &["jpg", "jpeg"])
                .set_file_name(name.clone())
                .save_file(),
            Self::SaveAiAnswer(_, crate::liveai::SaveAs::Word) => new()
                .add_filter("Word", &["docx"])
                .set_file_name("symphony-ai-report.docx")
                .save_file(),
            Self::SaveAiAnswer(_, crate::liveai::SaveAs::Text) => new()
                .add_filter("Text", &["txt"])
                .set_file_name("symphony-ai-report.txt")
                .save_file(),
            Self::SaveAiAnswer(_, crate::liveai::SaveAs::Any) => new()
                .add_filter("Markdown", &["md"])
                .add_filter("Word", &["docx"])
                .add_filter("PowerPoint", &["pptx"])
                .add_filter("PDF", &["pdf"])
                .add_filter("Hanword", &["hwpx"])
                .add_filter("HTML", &["html"])
                .add_filter("Text", &["txt"])
                .set_file_name("symphony-ai-report.md")
                .save_file(),
            Self::SuiteData(_) => new()
                .add_filter("CSV / JSONL", &["csv", "jsonl"])
                .pick_file(),
            Self::CardImage(_) | Self::CanvasImage(_) | Self::NoteImage(_) => new()
                .add_filter(
                    t(lang, "이미지"),
                    &["png", "jpg", "jpeg", "webp", "bmp", "gif", "heic", "heif"],
                )
                .pick_file(),
            Self::CanvasVoice(..) => {
                return new()
                    .add_filter(t(lang, "음성·동영상 파일"), crate::speech::AUDIO_EXTENSIONS)
                    .pick_files()
                    .unwrap_or_default();
            }
            Self::AttachFiles(_) | Self::WidgetFiles => {
                return new()
                    .add_filter(
                        t(lang, "분석할 수 있는 파일"),
                        crate::attach::PICKER_EXTENSIONS,
                    )
                    .add_filter(t(lang, "녹음 파일"), crate::speech::AUDIO_EXTENSIONS)
                    .add_filter(t(lang, "모든 파일"), &["*"])
                    .pick_files()
                    .unwrap_or_default();
            }
            Self::FormFile(_) => new()
                .add_filter(t(lang, "워드·엑셀 양식"), crate::formfill::FORM_EXTENSIONS)
                .pick_file(),
            Self::SkillDir | Self::FileNodeDir | Self::KnowledgeDir(_) => new().pick_folder(),
        };
        picked.into_iter().collect()
    }
}

/// The one file dialog that can be open at a time.
#[derive(Default)]
pub(crate) struct FileDialogs {
    open: Option<(FileFor, Receiver<Vec<PathBuf>>)>,
    refused: bool,
    /// The folder of the last file picked: the next dialog opens there.
    last_dir: Option<PathBuf>,
    /// The main window (its handle), the dialogs' owner.
    parent: Option<isize>,
}

impl FileDialogs {
    pub(crate) fn ask(&mut self, purpose: FileFor, lang: Lang) {
        self.ask_over(purpose, lang, self.parent);
    }

    /// `ask` over another window of the app than the main one.
    pub(crate) fn ask_over(&mut self, purpose: FileFor, lang: Lang, parent: Option<isize>) {
        let shown = purpose.clone();
        let dir = self.last_dir.clone();
        self.ask_with(purpose, move || shown.show(lang, dir, parent));
    }

    pub(crate) fn set_parent(&mut self, parent: Option<isize>) {
        self.parent = parent;
    }

    /// The main window, as `parent_of` gave it.
    pub(crate) fn parent(&self) -> Option<isize> {
        self.parent
    }

    fn ask_with(&mut self, purpose: FileFor, pick: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        if self.open.is_some() {
            self.refused = true;
            return;
        }
        let (tx, rx) = mpsc::channel();
        crate::aside::spawn("file-dialog", move || {
            let _ = tx.send(pick());
        });
        self.open = Some((purpose, rx));
    }

    /// What the open dialog was asked for.
    #[cfg(test)]
    pub(crate) fn asked(&self) -> Option<&FileFor> {
        self.open.as_ref().map(|(f, _)| f)
    }

    /// The document it was opened for is gone, so its answer must not touch the new one:
    /// node ids restart with each document.
    pub(crate) fn forget(&mut self) {
        self.open = None;
    }

    fn answer(&mut self) -> Option<(FileFor, Vec<PathBuf>)> {
        let (_, rx) = self.open.as_ref()?;
        let paths = match rx.try_recv() {
            Ok(paths) => paths,
            Err(TryRecvError::Empty) => return None,
            // The dialog's thread died: same as cancelling.
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        if let Some(p) = paths.first() {
            let dir = if p.is_dir() {
                Some(p.as_path())
            } else {
                p.parent()
            };
            self.last_dir = dir.map(Path::to_path_buf);
        }
        self.open.take().map(|(purpose, _)| (purpose, paths))
    }
}

impl App {
    /// Called once a frame.
    pub(crate) fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if let Some(rx) = &self.image_save {
            let done = match rx.try_recv() {
                Err(TryRecvError::Empty) => None,
                Ok(done) => Some(done),
                // Its thread died.
                Err(TryRecvError::Disconnected) => Some(Err("?".to_string())),
            };
            if let Some(done) = done {
                self.image_save = None;
                self.status = match done {
                    Ok(false) => t(lang, "이미지를 저장했습니다.").to_string(),
                    Ok(true) => {
                        t(lang, "이미지를 저장했습니다. 길어서 앞부분만 담았습니다.").to_string()
                    }
                    Err(e) => t(lang, "이미지 저장 실패: {e}").replace("{e}", &e),
                };
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if std::mem::take(&mut self.file_dialogs.refused) {
            // It can sit behind this window (it does not block it): say where to find it.
            self.status = t(
                lang,
                "파일 창이 이미 열려 있습니다. 작업 표시줄이나 Alt+Tab으로 앞으로 가져오세요.",
            )
            .to_string();
        }
        if self.file_dialogs.open.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let Some((purpose, paths)) = self.file_dialogs.answer() else {
            return;
        };
        if let Some(path) = paths.first() {
            let path = path.clone();
            self.use_picked(purpose, &path, paths);
        }
    }

    /// Asks where to save a picture of the canvas (`whole`: fitted to all of it first).
    pub(crate) fn ask_canvas_picture(&mut self, whole: bool) {
        let name = crate::canvasshot::suggested_name(&self.config.doc_path);
        self.file_dialogs
            .ask(FileFor::SaveCanvasImage(whole, name), self.config.lang);
    }

    /// Draws the results to a PNG file, on a thread: a long one takes a second or more.
    pub(crate) fn save_result_image(&mut self, path: &Path) {
        let lang = self.config.lang;
        let sections = crate::resultimage::sections(&self.nodes, lang);
        if sections.is_empty() {
            self.status = t(lang, "아직 출력이 없습니다. 노드를 실행하세요.").to_string();
            return;
        }
        let path = path.to_path_buf();
        let title = t(lang, "Symphony Canvas 결과");
        let (tx, rx) = mpsc::channel();
        crate::aside::spawn("result-picture", move || {
            // Whole in memory first: a failure leaves the file that was there.
            let saved = crate::resultimage::png(title, &sections, lang).and_then(|(png, cut)| {
                crate::store::replace_file(&path, &png).map_err(|e| e.to_string())?;
                Ok(cut)
            });
            let _ = tx.send(saved);
        });
        self.image_save = Some(rx);
        self.status = t(lang, "이미지를 저장하는 중…").to_string();
    }

    pub(crate) fn use_picked(&mut self, purpose: FileFor, path: &Path, paths: Vec<PathBuf>) {
        let lang = self.config.lang;
        match purpose {
            FileFor::OpenCanvas => self.request_open(path.to_path_buf()),
            FileFor::WidgetFiles => {
                for path in paths {
                    self.give_widget(crate::widgettalk::What::File(path.display().to_string()));
                }
            }
            FileFor::ExportCanvas => {
                // A file meant for sharing: no saved key or alarm tokens.
                let doc = self.snapshot().for_sharing();
                self.status = match export_to(path, &doc) {
                    Ok(()) => {
                        let done = t(lang, "캔버스를 내보냈습니다.");
                        // What the person typed goes as it is: a key in it is told.
                        let held = crate::store::holds_credentials(&doc);
                        if held.is_empty() {
                            done.to_string()
                        } else {
                            let held: Vec<&str> = held.iter().map(String::as_str).collect();
                            let note = t(
                                lang,
                                "키나 비밀번호처럼 보이는 글이 든 노드가 있으니 넘기기 전에 확인하세요: {names}",
                            )
                            .replace("{names}", &crate::state::some_names(&held));
                            format!("{done} {note}")
                        }
                    }
                    Err(e) => t(lang, "내보내기 실패: {e}").replace("{e}", &e.to_string()),
                };
            }
            FileFor::ExportBundle => self.export_bundle(path),
            FileFor::SaveAs(_) => self.save_document_aside(path),
            FileFor::SaveThenNew => {
                // Cancelled in the confirm window while the file dialog was still up.
                if self.new_confirm_open && self.save_document_to(path) {
                    self.new_confirm_open = false;
                    self.reset_workspace();
                }
            }
            FileFor::SaveThenOpen(open) => {
                // Only the file still waiting to open (not cancelled meanwhile).
                if self.pending_open.as_ref() == Some(&open) && self.save_document_to(path) {
                    self.pending_open = None;
                    self.open_picked(&open);
                }
            }
            FileFor::SaveResults => {
                // A table for a spreadsheet or a program, by the name picked.
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if ext == "png" {
                    return self.save_result_image(path);
                }
                let text = match ext.as_str() {
                    "csv" => crate::share::results_table(&self.nodes, false, false),
                    "json" => crate::share::results_table(&self.nodes, true, false),
                    _ => crate::share::to_markdown(
                        t(lang, "Symphony Canvas 결과"),
                        &crate::node::combined_results(&self.nodes),
                    ),
                };
                self.status = match crate::store::replace_file(path, text.as_bytes()) {
                    Ok(()) => t(lang, "문서를 저장했습니다.").to_string(),
                    Err(e) => t(lang, "문서 저장 실패: {e}").replace("{e}", &e.to_string()),
                };
            }
            FileFor::SaveResultImage => self.save_result_image(path),
            FileFor::SaveCanvasImage(whole, _) => {
                self.shoot_canvas(&crate::canvasshot::picture_path(path), whole)
            }
            FileFor::SaveAiAnswer(id, as_) => self.save_live_ai(id, as_, path),
            FileFor::CardImage(id) => self.set_card_image(id, path),
            FileFor::CanvasImage(at) => {
                self.add_image_note(path, at);
            }
            FileFor::CanvasVoice(at, analyze) => {
                let paths = paths.iter().map(|p| p.display().to_string()).collect();
                self.add_voice_files(paths, at, analyze);
            }
            FileFor::NoteImage(id) => self.set_note_image(id, path),
            FileFor::SaveTable(id, kind, _) => self.save_table_file(id, kind, path),
            FileFor::ImportTable(at) => {
                self.import_table_file(path, at);
            }
            FileFor::AttachFiles(id) => {
                if self.nodes.iter().any(|n| n.id == id) {
                    self.push_undo();
                    self.attach_files(id, paths.iter().map(|p| p.display().to_string()).collect());
                }
            }
            FileFor::FormFile(id) => self.set_form_file(id, &path.display().to_string()),
            FileFor::SkillDir => {
                self.config.skill_dirs.push(path.display().to_string());
                self.mark_dirty();
                self.rescan_skills();
            }
            FileFor::FileNodeDir => {
                self.config.file_dir = path.display().to_string();
                self.mark_dirty();
            }
            FileFor::SuiteData(name) => {
                match self.extras.suites.iter_mut().find(|s| s.name == name) {
                    Some(s) => {
                        s.dataset = path.display().to_string();
                        self.mark_dirty();
                    }
                    None => self.status = gone_while_picking(self.config.lang, &name),
                }
            }
            FileFor::KnowledgeDir(name) => {
                match self.config.knowledge.iter_mut().find(|k| k.name == name) {
                    Some(kb) => {
                        kb.folders.push(path.display().to_string());
                        self.mark_dirty();
                    }
                    None => self.status = gone_while_picking(self.config.lang, &name),
                }
            }
            FileFor::ImportBlueprint => self.load_blueprint_file(path),
            FileFor::ExportBlueprint(_) => self.write_blueprint_preview(path),
        }
    }

    pub(crate) fn set_card_image(&mut self, id: usize, path: &Path) {
        // Deleted while the dialog was open.
        if !self.nodes.iter().any(|n| n.id == id) {
            return;
        }
        let path = match crate::photo::shown(path) {
            Ok(path) => path,
            Err(e) => {
                self.status = crate::i18n::translated(self.config.lang, &e);
                return;
            }
        };
        self.push_undo();
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.image_path = Some(path.display().to_string());
            n.symbol.clear();
        }
        self.node_textures.remove(&id);
        self.touched.insert(id);
        self.dirty = true;
        self.status = t(self.config.lang, "대표 이미지를 설정했습니다.").to_string();
    }
}

/// The list entry a dialog was for is gone (removed or renamed while it was open).
fn gone_while_picking(lang: crate::i18n::Lang, name: &str) -> String {
    crate::i18n::t(
        lang,
        "'{name}'이(가) 대화상자가 열린 사이에 지워지거나 이름이 바뀌어 고른 것을 넣지 않았습니다.",
    )
    .replace("{name}", name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::headless_app;
    use std::time::Instant;

    /// U7 (2026-11-25): a folder picked for a base removed while the dialog was open goes
    /// to no other base; one still there gets it.
    #[test]
    fn a_pick_goes_to_the_entry_it_was_for_or_nowhere() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.config.knowledge = ["가", "나", "다"]
            .map(crate::knowledge::KbConfig::new)
            .into();
        let picked = Path::new("C:/docs");
        // Asked for "나" (second); "가" is removed meanwhile, so "나" is now first.
        app.config.knowledge.remove(0);
        app.use_picked(FileFor::KnowledgeDir("나".to_string()), picked, vec![]);
        assert_eq!(
            app.config.knowledge[0].folders.last().map(String::as_str),
            Some("C:/docs")
        );
        assert!(
            app.config.knowledge[1]
                .folders
                .iter()
                .all(|f| f != "C:/docs")
        );
        // Asked for a base that is gone: nothing changes, and the status says why.
        let before = app.config.knowledge.clone();
        app.use_picked(FileFor::KnowledgeDir("가".to_string()), picked, vec![]);
        assert_eq!(app.config.knowledge, before);
        assert!(app.status.contains("'가'"), "{}", app.status);
    }

    /// Polls until the dialog's answer has been used.
    fn settle(app: &mut App, ctx: &egui::Context) {
        let started = Instant::now();
        while app.file_dialogs.open.is_some() {
            assert!(started.elapsed() < Duration::from_secs(5), "no answer");
            app.poll_file_dialog(ctx);
            std::thread::yield_now();
        }
    }

    fn answer_with(path: &str) -> impl FnOnce() -> Vec<PathBuf> + Send + 'static + use<> {
        let path = PathBuf::from(path);
        move || vec![path]
    }

    #[test]
    fn an_open_dialog_leaves_the_ui_thread_free() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let (release, wait) = mpsc::channel::<()>();
        app.file_dialogs.ask_with(FileFor::FileNodeDir, move || {
            let _ = wait.recv();
            vec![PathBuf::from("C:/picked")]
        });

        let started = Instant::now();
        for _ in 0..20 {
            app.poll_file_dialog(&ctx);
        }
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(app.file_dialogs.open.is_some(), "still waiting");
        assert_eq!(app.config.file_dir, "", "nothing used before the answer");

        release.send(()).unwrap();
        settle(&mut app, &ctx);
        assert_eq!(
            app.config.file_dir,
            Path::new("C:/picked").display().to_string()
        );
        assert!(app.dirty);
    }

    #[test]
    fn a_second_dialog_waits_its_turn_and_says_so() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let (release, wait) = mpsc::channel::<()>();
        app.file_dialogs.ask_with(FileFor::FileNodeDir, move || {
            let _ = wait.recv();
            Vec::new()
        });
        app.file_dialogs
            .ask_with(FileFor::SkillDir, answer_with("C:/other"));
        app.poll_file_dialog(&ctx);
        assert!(app.status.contains("이미 열려"), "{}", app.status);
        assert_eq!(
            app.file_dialogs.open.as_ref().map(|o| o.0.clone()),
            Some(FileFor::FileNodeDir)
        );
        release.send(()).unwrap();
        settle(&mut app, &ctx);
        assert!(app.config.skill_dirs.is_empty());

        // Free again once the first has closed.
        app.file_dialogs.ask_with(FileFor::SkillDir, Vec::new);
        assert!(app.file_dialogs.open.is_some());
    }

    #[test]
    fn cancelling_changes_nothing() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let undo_before = app.undo.len();
        app.dirty = false;
        app.file_dialogs.ask_with(FileFor::CardImage(1), Vec::new);
        settle(&mut app, &ctx);
        assert_eq!(app.nodes[0].image_path, None);
        assert_eq!(app.undo.len(), undo_before);
        assert!(!app.dirty);
    }

    #[test]
    fn a_dialog_whose_thread_dies_counts_as_cancelled() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.file_dialogs
            .ask_with(FileFor::FileNodeDir, || panic!("dialog failed"));
        settle(&mut app, &ctx);
        assert_eq!(app.config.file_dir, "");
    }

    #[test]
    fn a_picked_card_image_is_one_undo_step() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let undo_before = app.undo.len();
        app.file_dialogs
            .ask_with(FileFor::CardImage(1), answer_with("C:/a.png"));
        settle(&mut app, &ctx);
        assert!(app.nodes[0].image_path.is_some());
        assert_eq!(app.undo.len(), undo_before + 1);
        app.undo();
        assert_eq!(app.nodes[0].image_path, None);
    }

    /// A picture file for the given size, in a folder of its own.
    fn picture_file(w: u32, h: u32) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pc_dlg_pic_{}", crate::media::unique_stem("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("picked.png");
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]))
            .save(&path)
            .unwrap();
        path
    }

    #[test]
    fn a_picked_canvas_picture_lands_where_asked_in_one_undo_step() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let src = picture_file(300, 150);
        let undo_before = app.undo.len();
        let picked = src.display().to_string();
        app.file_dialogs.ask_with(
            FileFor::CanvasImage(Some([40.0, 60.0])),
            answer_with(&picked),
        );
        settle(&mut app, &ctx);
        assert_eq!(app.notes.len(), 1, "{}", app.status);
        let note = &app.notes[0];
        assert!(note.is_image());
        assert_eq!(note.pos, [40.0, 60.0]);
        assert_eq!(note.size, crate::node::image_note_size(300, 150, None));
        assert_eq!(app.undo.len(), undo_before + 1);
        app.undo();
        assert!(app.notes.is_empty());
        let _ = std::fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn a_new_picture_keeps_the_note_width_and_takes_its_shape() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let first = picture_file(200, 200);
        let id = app.add_image_note(&first, Some([0.0, 0.0])).unwrap();
        let width = app.notes[0].size[0];
        let old = app.notes[0].image.clone();
        let tall = picture_file(100, 300);
        let picked = tall.display().to_string();
        app.file_dialogs
            .ask_with(FileFor::NoteImage(id), answer_with(&picked));
        settle(&mut app, &ctx);
        let note = &app.notes[0];
        assert_ne!(note.image, old, "{}", app.status);
        assert_eq!(
            note.size,
            crate::node::image_note_size(100, 300, Some(width))
        );
        assert_eq!(note.size[0], width);
        app.undo();
        assert_eq!(app.notes[0].image, old);
        for f in [first, tall] {
            let _ = std::fs::remove_dir_all(f.parent().unwrap());
        }
    }

    #[test]
    fn a_picture_note_deleted_during_the_dialog_is_left_alone() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let src = picture_file(10, 10);
        let id = app.add_image_note(&src, None).unwrap();
        let (release, wait) = mpsc::channel::<()>();
        let picked = src.clone();
        app.file_dialogs.ask_with(FileFor::NoteImage(id), move || {
            let _ = wait.recv();
            vec![picked]
        });
        app.notes.clear();
        let undo_before = app.undo.len();
        release.send(()).unwrap();
        settle(&mut app, &ctx);
        assert_eq!(app.undo.len(), undo_before);
        assert!(app.notes.is_empty());
        let _ = std::fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn attaching_after_a_pick_is_undoable() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        app.file_dialogs.ask_with(FileFor::AttachFiles(1), || {
            vec![PathBuf::from("C:/a.txt"), PathBuf::from("C:/b.csv")]
        });
        settle(&mut app, &ctx);
        assert_eq!(app.nodes[0].attachments.len(), 2);
        app.undo();
        assert!(app.nodes[0].attachments.is_empty());
    }

    #[test]
    fn a_card_deleted_during_the_dialog_is_left_alone() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let (release, wait) = mpsc::channel::<()>();
        app.file_dialogs.ask_with(FileFor::CardImage(1), move || {
            let _ = wait.recv();
            vec![PathBuf::from("C:/a.png")]
        });
        app.nodes.clear();
        let undo_before = app.undo.len();
        release.send(()).unwrap();
        settle(&mut app, &ctx);
        assert_eq!(app.undo.len(), undo_before);
    }

    #[test]
    fn another_document_does_not_receive_the_answer() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let (release, wait) = mpsc::channel::<()>();
        app.file_dialogs.ask_with(FileFor::CardImage(1), move || {
            let _ = wait.recv();
            vec![PathBuf::from("C:/a.png")]
        });
        app.forget_document_state();
        assert!(app.file_dialogs.open.is_none());
        let _ = release.send(());
        for _ in 0..50 {
            app.poll_file_dialog(&ctx);
        }
        assert_eq!(app.nodes[0].image_path, None);
    }

    #[test]
    fn save_then_new_stops_if_the_confirm_was_closed_meanwhile() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.add_node("n".to_string(), "p".to_string(), true);
        let dir = std::env::temp_dir().join(format!("pc_dlg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kept.json");

        let picked = file.clone();
        app.new_confirm_open = false;
        app.file_dialogs
            .ask_with(FileFor::SaveThenNew, move || vec![picked]);
        settle(&mut app, &ctx);
        assert_eq!(app.nodes.len(), 1, "closed confirm: no reset");
        assert!(!file.exists());

        let picked = file.clone();
        app.new_confirm_open = true;
        app.file_dialogs
            .ask_with(FileFor::SaveThenNew, move || vec![picked]);
        settle(&mut app, &ctx);
        assert!(file.exists(), "saved before the reset");
        assert!(!app.new_confirm_open);
        assert!(!app.nodes.iter().any(|n| n.title == "n"), "reset ran");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
