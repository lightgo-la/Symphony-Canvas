//! The end of the app and what the next start makes of it.
//!
//! Closing saves first and stops when it cannot; Windows ending the session (log off, shut
//! down, an update) saves too, as no close reaches the app then. A start that finds the one
//! before it did not end says so, and one that ended twice right after starting is not
//! given the same canvas a third time.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::i18n::t;
use crate::state::App;

// ── The session ending (Windows) ────────────────────────────────

/// Nothing, asked whether it may end (it may yet be called off), or ending now.
static SESSION: AtomicU8 = AtomicU8::new(0);
const ASKED: u8 = 1;
const ENDING: u8 = 2;

/// Listens for the end of the Windows session on the main window. Neither winit nor eframe
/// does: a log-off ended the app with whatever the last autosave had, and all the words in
/// an open edit window were gone.
#[cfg(windows)]
pub(crate) fn listen_for_session_end(window: isize) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    static HEARD: std::sync::Once = std::sync::Once::new();
    HEARD.call_once(|| {
        // SAFETY: `window` is the app's own main window, on the thread that made it; the
        // procedure is a plain function that lives as long as the program.
        unsafe {
            SetWindowSubclass(window as _, Some(session_proc), 1, 0);
        }
    });
}

#[cfg(windows)]
unsafe extern "system" fn session_proc(
    window: windows_sys::Win32::Foundation::HWND,
    message: u32,
    w: windows_sys::Win32::Foundation::WPARAM,
    l: windows_sys::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageW, WM_ENDSESSION, WM_PAINT, WM_QUERYENDSESSION,
    };
    // The notification's icon speaks to this window too.
    if crate::toast::heard(message, l) {
        return 0;
    }
    let what = match message {
        WM_QUERYENDSESSION => ASKED,
        WM_ENDSESSION if w != 0 => ENDING,
        _ => 0,
    };
    if what != 0 {
        SESSION.store(what, Ordering::SeqCst);
        // A frame now, before this returns: Windows may end the process right after. The
        // frame's logic saves (`App::guard_close`).
        // SAFETY: a paint message to the app's own window, on its own thread.
        unsafe {
            SendMessageW(window, WM_PAINT, 0, 0);
        }
    }
    // SAFETY: the message as it came, to the procedure this one was put before.
    unsafe { DefSubclassProc(window, message, w, l) }
}

// ── What the last start left ────────────────────────────────────

/// How long a start has to last to count as having opened well.
const SETTLED_AFTER: Duration = Duration::from_secs(20);

/// Starts in a row that ended before they settled, from which the canvas is not opened by
/// itself, and from which the save file is not even read.
const EMPTY_FROM: u32 = 2;
const UNREAD_FROM: u32 = 3;

/// How the start before this one ended.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LastEnd {
    /// It did not end by itself: a crash, a power cut, the task manager.
    pub(crate) crashed: bool,
    /// Starts in a row, up to now, that ended that way before they had settled.
    pub(crate) quick: u32,
    /// `crash.log` was written to while it ran.
    pub(crate) logged: bool,
}

impl LastEnd {
    /// The canvas is set aside rather than opened: it may be what ends the app.
    pub(crate) fn sets_canvas_aside(self) -> bool {
        self.quick >= EMPTY_FROM
    }

    /// Not even the settings are read from the save file.
    pub(crate) fn leaves_file_unread(self) -> bool {
        self.quick >= UNREAD_FROM
    }
}

static LAST: std::sync::OnceLock<LastEnd> = std::sync::OnceLock::new();
/// The mark's file while this start runs; None once it ended well (or before `began`).
static MARK: Mutex<Option<PathBuf>> = Mutex::new(None);

/// How the start before this one ended (all well before `began`, and in tests).
pub(crate) fn last_end() -> LastEnd {
    LAST.get().copied().unwrap_or_default()
}

fn mark_path(store: &Path) -> PathBuf {
    store.with_extension("running")
}

/// Marks this start in the file `mark` and says how the one that left a mark there ended.
/// The mark is a count of the starts that ended early, or `ok` once this one has settled.
fn begin(mark: &Path) -> LastEnd {
    let left = std::fs::read_to_string(mark).ok();
    let changed = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let logged = left.is_some()
        && changed(&mark.with_file_name("crash.log"))
            .is_some_and(|log| changed(mark).is_none_or(|start| log >= start));
    let last = LastEnd {
        crashed: left.is_some(),
        quick: left.map_or(0, |t| {
            t.trim().parse::<u32>().map_or(0, |n| n.saturating_add(1))
        }),
        logged,
    };
    if let Some(dir) = mark.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(mark, last.quick.to_string());
    last
}

/// Called once, at the start of the app that has the save file `store` to itself.
pub(crate) fn began(store: &Path) {
    let mark = mark_path(store);
    let _ = LAST.set(begin(&mark));
    *MARK.lock().unwrap_or_else(|p| p.into_inner()) = Some(mark);
    let _ = std::thread::Builder::new()
        .name("settled".to_string())
        .spawn(|| {
            std::thread::sleep(SETTLED_AFTER);
            if let Some(mark) = &*MARK.lock().unwrap_or_else(|p| p.into_inner()) {
                let _ = std::fs::write(mark, "ok");
            }
        });
}

/// The app ends as it should: nothing for the next start to tell.
pub(crate) fn ended() {
    if let Some(mark) = MARK.lock().unwrap_or_else(|p| p.into_inner()).take() {
        let _ = std::fs::remove_file(mark);
    }
}

// ── The window closing ──────────────────────────────────────────

/// How often the words in an open edit window are kept.
pub(crate) const KEEP_DRAFT_EVERY: Duration = Duration::from_secs(5);

/// The words of an open edit window, kept with their card in case the app does not get to
/// close: whose they are, what it kept before them, and when.
pub(crate) struct Draft {
    pub(crate) node: usize,
    pub(crate) text: String,
    pub(crate) before: Option<String>,
    pub(crate) at: Instant,
}

impl App {
    /// Before anything else in a frame: a close (or the end of the session) saves first.
    /// Where the save fails the close is called off and the person asked; closed without a
    /// word, the last changes were in no file.
    pub(crate) fn guard_close(&mut self, ctx: &egui::Context) {
        match SESSION.swap(0, Ordering::SeqCst) {
            ASKED => {
                self.save_for_close();
            }
            ENDING => {
                self.save_for_close();
                self.end_of_run_records();
                ended();
                // Windows ends the program after this: there is no window closing after
                // which a new version fetched goes in, and it was thrown away at the next
                // start. Not started again: the session is over.
                self.update_restart = false;
                self.finish_update();
            }
            _ => {}
        }
        if !ctx.input(|i| i.viewport().close_requested()) || self.close_anyway {
            return;
        }
        if self.save_for_close() {
            self.close_failed = None;
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        // Closed later, it is closed: a restart for an update that was called off with this
        // close came at that one (12-27, B22). It is still wanted when the question is
        // answered with going on.
        self.restart_held |= std::mem::take(&mut self.update_restart);
        // Closed from the taskbar while minimized: there is a question to answer.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.close_failed = Some(self.status.clone());
        ctx.request_repaint();
    }

    /// Everything the canvas has goes to the app's own copy. `false`: it could not, and
    /// something would be lost (where the view was is not worth asking about).
    pub(crate) fn save_for_close(&mut self) -> bool {
        self.settle_doc_save();
        // The words of an open edit window, kept with their card a moment ago but on no disk
        // yet, are worth asking about as well (12-27, B21).
        let words = self.copy_behind && self.edit_win.as_ref().is_some_and(|w| w.changed());
        self.keep_open_edit();
        // Of the last frame: no autosave has said yet that the document's file is older
        // (12-27, B24).
        if self.dirty {
            self.doc_dirty = true;
        }
        if let Some(Err(_)) = self.autosaver.wait() {
            self.copy_not_written();
        }
        if !self.dirty && !self.copy_behind {
            return true;
        }
        let worth_asking = self.dirty || self.copy_owed || words;
        self.save_now() || !worth_asking
    }

    /// A batch still running can be taken up again on the next start; the records of what
    /// ended are on the disk before the app is gone.
    pub(crate) fn end_of_run_records(&mut self) {
        if self.batch.is_active() {
            self.end_run_record(crate::runctl::RunState::Interrupted);
        }
        self.runctl.flush();
    }

    /// Files still being written on threads of their own: the canvas kept when another took
    /// its place, a picture of the results. The process would end in the middle of them.
    pub(crate) fn wait_for_files(&mut self) {
        self.end_kb_job();
        for job in self.keeping.drain(..) {
            let _ = job.join();
        }
        let limit = Duration::from_secs(30);
        if let Some(rx) = self.image_save.take() {
            let _ = rx.recv_timeout(limit);
        }
        if let Some(rx) = self.canvas_save.take() {
            let _ = rx.recv_timeout(limit);
        }
        // An AI answer saved as a document: a PDF opens a browser first, and closed before it
        // was there, there was no file and no word of it.
        if let Some(rx) = self.live_ai.save_under_way() {
            let _ = rx.recv_timeout(limit);
        }
    }

    /// Says when the canvas that was replaced could not be kept.
    pub(crate) fn poll_keeping(&mut self) {
        let mut i = 0;
        while i < self.keeping.len() {
            if !self.keeping[i].is_finished() {
                i += 1;
                continue;
            }
            let ended = self.keeping.swap_remove(i).join();
            if let Err(e) = ended.unwrap_or_else(|_| Err("the thread stopped".to_string())) {
                self.status = t(
                    self.config.lang,
                    "바꾸기 전 캔버스를 따로 보관하지 못했습니다: {e}",
                )
                .replace("{e}", &e);
            }
        }
    }

    /// The words of an open edit window are kept with their card every few seconds: they
    /// were in memory only, and a crash or a power cut took all of them. Once the window is
    /// gone (put in or let go), the card has back what it kept before.
    pub(crate) fn tend_draft(&mut self) {
        let of = self.edit_win.as_ref().map(|w| w.target.node());
        if let Some(d) = self.draft.take_if(|d| Some(d.node) != of)
            && let Some(n) = self.nodes.iter_mut().find(|n| n.id == d.node)
            && n.kept_edit.as_deref() == Some(&d.text)
        {
            n.kept_edit = d.before;
            self.copy_behind = true;
        }
        let due = self
            .draft
            .as_ref()
            .is_none_or(|d| d.at.elapsed() >= KEEP_DRAFT_EVERY);
        if of.is_some() && due && self.keep_edit_words() {
            self.copy_behind = true;
        }
    }

    /// What a start says of the one before it, when that one did not end by itself.
    pub(crate) fn last_end_note(&self, last: LastEnd) -> String {
        let lang = self.config.lang;
        let mut note = t(
            lang,
            "지난번에 앱이 갑자기 꺼졌습니다. 마지막으로 자동 저장된 상태에서 이어집니다.",
        )
        .to_string();
        if last.logged
            && let Some(log) = crate::store::store_path().map(|p| p.with_file_name("crash.log"))
        {
            note.push(' ');
            note.push_str(&t(lang, "기록: {path}").replace("{path}", &log.display().to_string()));
        }
        note
    }

    /// The close was called off because the canvas could not be saved: what now?
    pub(crate) fn render_close_failed(&mut self, ctx: &egui::Context) {
        let Some(why) = self.close_failed.clone() else {
            return;
        };
        let lang = self.config.lang;
        self.stage_modal_rect(ctx, "modal-close-failed");
        let in_file = (!self.has_unsaved_work()).then(|| self.config.doc_path.clone());
        let mut open = true;
        let mut picked = None;
        let pal = crate::theme::palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-close-failed",
            crate::gui::Icon::Warn,
            t(lang, "저장하지 못해 닫지 않았습니다"),
            lang,
            self.config.theme,
        )
        .size(480.0, 200.0)
        .confirm()
        .show(ctx, &mut open, |ui| {
            ui.label(&why);
            match &in_file {
                // Saved to a file of its own meanwhile: only the app's copy is behind.
                Some(path) => ui.label(
                    t(lang, "이 캔버스의 내용은 {path}에 저장돼 있습니다.").replace("{path}", path),
                ),
                None => ui.label(t(lang, "이대로 닫으면 마지막 변경이 사라집니다.")),
            };
            use crate::gui::Weight::{Danger, Plain, Primary};
            picked = crate::gui::footer(
                ui,
                &pal,
                &[
                    (t(lang, "다른 이름으로 저장"), Primary),
                    (t(lang, "다시 시도"), Plain),
                    (t(lang, "그래도 닫기"), Danger),
                ],
            );
        });
        match picked {
            Some(0) => self.ask_save_as(),
            Some(1) => {
                self.close_failed = None;
                self.update_restart = std::mem::take(&mut self.restart_held);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(_) => {
                self.close_anyway = true;
                self.update_restart = std::mem::take(&mut self.restart_held);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None if !open => {
                self.close_failed = None;
                self.restart_held = false;
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12-31: a new version fetched goes in when the PC is shut down with the app open.
    /// Only Windows has the app fetch one.
    #[cfg(windows)]
    #[test]
    fn a_fetched_version_goes_in_at_the_end_of_the_session() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
        let dir = std::env::temp_dir().join(format!("symphony-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("SymphonyCanvas.exe");
        for asked in [ASKED, ENDING] {
            std::fs::write(&exe, "old").unwrap();
            std::fs::write(dir.join("SymphonyCanvas.exe.new"), "new").unwrap();
            app.update_exe = Some(exe.clone());
            app.config.auto_update = true;
            app.update = crate::selfupdate::ready_for_test(&exe, b"new");
            SESSION.store(asked, Ordering::SeqCst);
            app.guard_close(&ctx);
            // Only asked whether it may end, it may yet go on.
            let want = if asked == ENDING { "new" } else { "old" };
            assert_eq!(std::fs::read_to_string(&exe).unwrap(), want);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each start that ends before it settled counts; one that settled, or ended well,
    /// starts the count over.
    #[test]
    fn starts_that_end_early_are_counted() {
        let dir = crate::store::TestDir::new("sc_running");
        let mark = mark_path(&dir.path().join("save.json"));
        assert_eq!(begin(&mark), LastEnd::default());
        // It crashed at once, and so did the next.
        let second = begin(&mark);
        assert_eq!((second.crashed, second.quick), (true, 1));
        assert!(!second.sets_canvas_aside());
        let third = begin(&mark);
        assert!(third.sets_canvas_aside() && !third.leaves_file_unread());
        assert!(begin(&mark).leaves_file_unread());
        // It ran a while and crashed then: that is not the canvas's doing.
        std::fs::write(&mark, "ok").unwrap();
        let later = begin(&mark);
        assert_eq!((later.crashed, later.quick), (true, 0));
        std::fs::remove_file(&mark).unwrap();
        assert_eq!(begin(&mark), LastEnd::default());
        // A mark cut short by the power cut that ended it.
        std::fs::write(&mark, "").unwrap();
        let last = begin(&mark);
        assert_eq!((last.quick, last.logged), (0, false));
        // What it wrote in the log as it crashed is told of.
        std::fs::write(mark.with_file_name("crash.log"), "panic").unwrap();
        assert!(begin(&mark).logged);
    }
}
