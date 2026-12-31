//! The desktop widget: a small window of its own that stays above other programs. A question
//! is asked and its answer read there, or a card of the canvas is run, with the big window
//! out of the way. A key opens it from any program (`hotkey`), and a run that ended while
//! nobody looked is told (`toast`). What a question takes along is in `widgettalk`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, CornerRadius, Key, Margin, Rect, ResizeDirection, RichText, Sense, Stroke,
    ViewportCommand, ViewportId, vec2,
};

use crate::assistui::{line, mark_line, send_button, turning};
use crate::filegen::Block;
use crate::gui::{Icon, icon_button, paint_icon};
use crate::i18n::t;
use crate::llm::{LlmClient, LlmError, LlmOutput, Usage};
use crate::node::NodeMode;
use crate::state::App;
use crate::store::Provider;
use crate::theme::{Palette, TEXT_SMALL, bold, err_ink, mix, palette, subtle, subtle_ink};
use crate::widgettalk::{Given, QUICK, Quick, What};

/// Its first size, the smallest it can be made, and the biggest one that is believed.
const SIZE: [f32; 2] = [360.0, 430.0];
const MIN: [f32; 2] = [280.0, 260.0];
const MOST: [f32; 2] = [1600.0, 1600.0];
/// The size of the words in it.
const TEXT: f32 = 14.0;
/// Questions and answers it keeps.
pub(crate) const KEPT: usize = 100;
/// How long "press again" to clear them stays armed.
const ARMED: Duration = Duration::from_secs(4);
/// How far from its border the window is taken hold of.
const EDGE: f32 = 6.0;
/// What is reckoned for an answer when a request is held to the run's budget.
const ANSWER: u64 = 1_500;

/// Where it is and how it answers on this PC (a setting; a shared canvas never carries it).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub open: bool,
    /// Above other programs.
    pub on_top: bool,
    /// Its top left corner on the desktop, in points; None: the screen's top right.
    #[serde(deserialize_with = "crate::store::lenient")]
    pub at: Option<[f32; 2]>,
    /// The same in the desktop's own dots. Points are another length on each screen: read
    /// with the scale of the big window's, a place on a screen with another one was lost.
    #[serde(
        deserialize_with = "crate::store::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub at_px: Option<[i32; 2]>,
    #[serde(deserialize_with = "crate::store::lenient")]
    pub size: Option<[f32; 2]>,
    /// The AI that answers its questions; None: the app's own.
    #[serde(deserialize_with = "crate::store::lenient")]
    pub provider: Option<Provider>,
    /// The key that opens and closes it from any program (Windows; `hotkey::KEYS`). Empty:
    /// none.
    pub key: String,
    /// What was copied comes along when that key opens it.
    pub clip: bool,
    /// A run that ended, or a node that waits for a person, is told by a notification
    /// (Windows) when nobody looks at the app.
    pub notify: bool,
    /// Its questions and answers are there again after the next start.
    pub keep: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            open: false,
            on_top: true,
            at: None,
            at_px: None,
            size: None,
            provider: None,
            key: crate::hotkey::KEYS[0].to_string(),
            clip: true,
            notify: true,
            keep: true,
        }
    }
}

/// How a question ended.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum End {
    /// Not yet.
    Asked,
    Told,
    Stopped,
    Failed(String),
}

/// The conversation of a question of an earlier start: none goes on from it.
fn no_thread() -> u64 {
    u64::MAX
}

/// A question asked in the widget, and what came of it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Talk {
    pub(crate) id: u64,
    pub(crate) ask: String,
    pub(crate) answer: String,
    pub(crate) end: End,
    pub(crate) provider: Provider,
    model: String,
    pub(crate) usage: Option<Usage>,
    pub(crate) cost: Option<f64>,
    /// What it used is reckoned, not told by the service (it was stopped).
    estimated: bool,
    /// It stands on pages of the web (`autoweb`).
    pub(crate) searched: bool,
    /// It is a card of the canvas already.
    pub(crate) kept: bool,
    /// When it was asked (Unix seconds).
    pub(crate) at: i64,
    /// What went along with it, by name.
    pub(crate) with: Vec<String>,
    /// The conversation it is a part of.
    #[serde(skip, default = "no_thread")]
    pub(crate) thread: u64,
    /// What went along with it; never on the disk.
    #[serde(skip)]
    pub(crate) given: Vec<Arc<What>>,
}

/// What a request came back with.
struct Answered {
    /// The answer, or why there is none.
    out: Result<LlmOutput, String>,
    usage: Option<Usage>,
    estimated: bool,
    searched: bool,
    /// Files that went only in part.
    cuts: Vec<crate::attach::Cut>,
}

impl Answered {
    fn failed(why: String) -> Self {
        Self {
            out: Err(why),
            usage: None,
            estimated: false,
            searched: false,
            cuts: Vec::new(),
        }
    }
}

struct Job {
    /// The question it answers.
    talk: u64,
    /// What lay by the box when it was asked: cleared away with the answer.
    used: Vec<Arc<What>>,
    rx: mpsc::Receiver<Answered>,
    /// The answer as it streams in.
    partial: Arc<Mutex<String>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    timeout: Duration,
    heard: Arc<crate::retry::Heard>,
    /// The web is being searched for it right now.
    looking: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// How its window is made. Told anew every frame, it stays as it was when it opened: a
/// place that followed the window would pull it back from where it is being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    at: Option<[f32; 2]>,
    size: [f32; 2],
    /// It takes the keyboard: a person called it. Back with the app, it does not.
    active: bool,
}

/// Where the window is to be, in the desktop's dots, and how often it was sent there: made
/// on one screen, it can open at another place on a second one with another scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    to: [i32; 2],
    sent: u8,
}

/// The most times the window is sent to its place. The answer to one comes a frame or two
/// later.
const SENDS: u8 = 12;

impl Way {
    /// The place to send the window to that is at `now`; None: it is there, or cannot be.
    fn next(&mut self, now: [i32; 2], points: f32) -> Option<egui::Pos2> {
        let there = (0..2).all(|i| (self.to[i] - now[i]).abs() <= 2);
        if there || self.sent >= SENDS {
            return None;
        }
        self.sent += 1;
        let [x, y] = self.to.map(|v| v as f32 / points);
        Some(egui::pos2(x, y))
    }
}

/// A place in points as dots of the desktop.
fn dots(at: egui::Pos2, points: f32) -> [i32; 2] {
    [at.x, at.y].map(|v| (v * points).round() as i32)
}

#[derive(Default)]
pub(crate) struct Widget {
    way: Option<Way>,
    pub(crate) draft: String,
    /// The card it runs, and the document that is in; None: a question of its own.
    pub(crate) card: Option<(String, usize)>,
    pub(crate) talks: Vec<Talk>,
    /// Which of them is shown.
    pub(crate) shown: usize,
    /// The conversation the next question is a part of.
    pub(crate) thread: u64,
    /// Those of the last start were read.
    pub(crate) loaded: bool,
    /// What goes along with the next question.
    pub(crate) given: Vec<Given>,
    job: Option<Job>,
    /// Stopped ones whose bill is still to come.
    late: Vec<Job>,
    /// Why nothing was started.
    pub(crate) note: String,
    start: Option<Start>,
    called: bool,
    /// It was opened a frame ago by its key: brought up over the program that was in front.
    raise: bool,
    /// Frames the message box still asks for the keyboard.
    pub(crate) focus: u8,
    /// The cursor goes behind what was put in the box.
    pub(crate) to_end: bool,
    /// The answer on show, taken apart: once for each text.
    read: Option<(u64, Vec<Block>)>,
    /// The card last typed in here, and the undo step those letters went into: its number,
    /// and how many there were with it.
    typed: Option<(usize, u64, usize)>,
    /// Enter was pressed; it is sent a frame later, with what the input method still held.
    due: bool,
    /// The run asks something in the big window: that is brought back.
    pub(crate) asks_big: bool,
    /// The key that opens it from anywhere, and for which setting it was asked for.
    pub(crate) hotkey: Option<crate::hotkey::Hotkey>,
    key_for: Option<String>,
    /// Another program has that key.
    pub(crate) key_taken: bool,
    /// The last answer copied here: no news when the key brings it back.
    copied: Option<u64>,
    /// What to tell a person who is not looking, and the card it is about.
    news: Option<(String, Option<usize>)>,
    news_card: Option<usize>,
    /// The nodes that waited for a person when last looked at.
    waited: Vec<usize>,
    /// A card run from here, whose end is told.
    runs: Option<usize>,
    /// Pressed once, "clear the questions" asks for a second press.
    clear_armed: Option<Instant>,
}

/// What was pressed, done once the window is drawn.
enum Act {
    Go,
    Stop,
    Copy(String),
    Keep(u64),
    See(usize),
    Show(usize),
    Pick(Option<usize>),
    Ai(Option<Provider>),
    /// Asked with one press.
    Quick(Quick),
    /// Files are picked to go along.
    Attach,
    /// One of the things that go along is taken out.
    TakeOut(usize),
    NewTalk,
    /// The whole run is stopped.
    StopRun,
    /// Another key opens it from anywhere (empty: none).
    Key(&'static str),
    Clip(bool),
    Notify(bool),
    KeepTalks(bool),
    ClearTalks,
    Settings,
    Top,
    /// The big window put away, or brought back.
    Big(bool),
    Close,
}

/// Whether the window's header would be on a screen with the window at `at`: a monitor that
/// was unplugged took it along.
fn reachable(at: [f32; 2], size: [f32; 2], on_a_screen: impl Fn([f32; 2]) -> bool) -> bool {
    at.iter().all(|v| v.is_finite()) && on_a_screen([at[0] + size[0] / 2.0, at[1] + 16.0])
}

/// A size read from the settings, as one a window can have.
fn sized(size: Option<[f32; 2]>) -> [f32; 2] {
    let size = size.filter(|s| s.iter().all(|v| v.is_finite()));
    let size = size.unwrap_or(SIZE);
    [
        size[0].clamp(MIN[0], MOST[0]),
        size[1].clamp(MIN[1], MOST[1]),
    ]
}

/// The top right of a screen. One to the left of the main one, or over it, has negative
/// places (12-27, D1).
fn corner_of(screen: Rect, size: [f32; 2]) -> [f32; 2] {
    [
        (screen.max.x - size[0] - 24.0).max(screen.min.x),
        screen.min.y + 72.0,
    ]
}

/// The screen the big window is on, in points; none while nothing is known of it.
fn screen_of(ctx: &egui::Context) -> Option<Rect> {
    let points = ctx.pixels_per_point();
    let (window, monitor) = ctx.input(|i| {
        let v = i.viewport();
        (v.outer_rect, v.monitor_size)
    });
    let first = monitor.map(|m| Rect::from_min_size(egui::Pos2::ZERO, m));
    let Some(window) = window else {
        return first;
    };
    let at = window.center();
    // Where a screen starts is not known everywhere: the window itself is on one.
    work_area([at.x, at.y], points)
        .or(first.filter(|s| s.contains(at)))
        .or(Some(window))
}

/// The screen at a point without its taskbar; the main one for a point on none.
#[cfg(windows)]
fn work_area(at: [f32; 2], points: f32) -> Option<Rect> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    };
    let point = POINT {
        x: (at[0] * points) as i32,
        y: (at[1] * points) as i32,
    };
    // SAFETY: a plain struct of numbers, for which zeros are valid.
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    // SAFETY: `info` is there for the call and says its own size.
    let known = unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY),
            &raw mut info,
        )
    };
    let r = info.rcWork;
    let at = |x: i32, y: i32| egui::pos2(x as f32 / points, y as f32 / points);
    (known != 0).then(|| Rect::from_min_max(at(r.left, r.top), at(r.right, r.bottom)))
}

#[cfg(not(windows))]
fn work_area(_: [f32; 2], _: f32) -> Option<Rect> {
    None
}

#[cfg(windows)]
fn on_a_screen(at: [f32; 2], points: f32) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    let point = POINT {
        x: (at[0] * points) as i32,
        y: (at[1] * points) as i32,
    };
    // SAFETY: it only looks the point up.
    !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_null()
}

/// The window manager keeps windows in reach there.
#[cfg(not(windows))]
fn on_a_screen(_: [f32; 2], _: f32) -> bool {
    true
}

/// Which border or corner of `window` the pointer is on.
fn edge_at(window: Rect, p: egui::Pos2) -> Option<ResizeDirection> {
    if !window.contains(p) {
        return None;
    }
    let (left, right) = (p.x - window.min.x < EDGE, window.max.x - p.x < EDGE);
    let (top, bottom) = (p.y - window.min.y < EDGE, window.max.y - p.y < EDGE);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (_, _, _, true) => ResizeDirection::South,
        _ => return None,
    })
}

fn edge_cursor(way: ResizeDirection) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    match way {
        ResizeDirection::North | ResizeDirection::South => C::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => C::ResizeHorizontal,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => C::ResizeNeSw,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => C::ResizeNwSe,
    }
}

/// The big window is put away.
fn big_is_away(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        let big = i.raw.viewports.get(&ViewportId::ROOT);
        big.and_then(|v| v.minimized) == Some(true)
    })
}

fn put_big_away(ctx: &egui::Context, away: bool) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(away));
    if !away {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    }
}

/// Ctrl+Enter (or Cmd+Enter), held down or not: it runs what is in the box once.
fn ctrl_enter(i: &egui::InputState) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if modifiers.command && !modifiers.shift && !modifiers.alt
        )
    })
}

fn widget_window() -> ViewportId {
    ViewportId(egui::Id::unique("widget_os_window"))
}

/// The window in front, when it is one of this app's: what was just pressed is in it.
#[cfg(all(windows, not(test)))]
fn front_window() -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    let mut of = 0;
    // SAFETY: plain questions to the system; the number is written into `of`.
    let window = unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, &mut of);
        window
    };
    (of == std::process::id()).then_some(window as isize)
}

#[cfg(not(all(windows, not(test))))]
fn front_window() -> Option<isize> {
    None
}

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl App {
    // ── Open and close ──────────────────────────────────────────────

    /// Opens the widget, or brings it up, with the cursor in its box.
    pub(crate) fn open_widget(&mut self) {
        if !self.config.widget.open {
            self.config.widget.open = true;
            self.mark_app_changed();
        }
        self.widget.called = true;
        self.widget.focus = 3;
    }

    pub(crate) fn close_widget(&mut self) {
        self.config.widget.open = false;
        self.widget.start = None;
        self.mark_app_changed();
    }

    pub(crate) fn toggle_widget(&mut self) {
        if self.config.widget.open {
            self.close_widget();
        } else {
            self.open_widget();
        }
    }

    pub(crate) fn widget_provider(&self) -> Provider {
        self.config.widget.provider.unwrap_or(self.config.provider)
    }

    /// The card it runs, when that is on this canvas still.
    pub(crate) fn widget_card(&self) -> Option<usize> {
        let (doc, id) = self.widget.card.as_ref()?;
        let here = *doc == self.extras.doc_id && self.nodes.iter().any(|n| n.id == *id);
        here.then_some(*id)
    }

    pub(crate) fn widget_busy(&self) -> bool {
        match self.widget_card() {
            Some(id) => self.widget_card_runs(id),
            None => self.widget.job.is_some(),
        }
    }

    /// Its question is on the way.
    pub(crate) fn widget_asks(&self) -> bool {
        self.widget.job.is_some()
    }

    pub(crate) fn widget_waits(&self) -> bool {
        !self.widget.late.is_empty()
    }

    fn widget_card_runs(&self, id: usize) -> bool {
        self.pending.contains_key(&id)
            || self.runctl.retry.contains_key(&id)
            || self.write_on.contains_key(&id)
            || (self.batch.is_active() && self.batch.queue().contains(&id))
    }

    // ── Asking ──────────────────────────────────────────────────────

    /// What Enter does: the card is run, or the question asked.
    pub(crate) fn run_widget(&mut self) {
        if self.widget_busy() {
            return;
        }
        self.widget.note.clear();
        match self.widget_card() {
            Some(id) => self.run_widget_card(id),
            None => self.ask_widget(),
        }
    }

    fn run_widget_card(&mut self, id: usize) {
        // What the card's own button would say in the big window's status line, which is
        // not seen from here.
        let before = std::mem::take(&mut self.status);
        let asked = self.modal_open();
        self.run_card(id);
        // A key that is missing is asked for in the big window.
        self.widget.asks_big = !asked && self.modal_open();
        if self.widget_card_runs(id) {
            self.widget.runs = Some(id);
        } else {
            self.widget.note = self.status.clone();
        }
        if self.status.is_empty() {
            self.status = before;
        }
    }

    fn ask_widget(&mut self) {
        let lang = self.config.lang;
        self.load_widget_talks();
        let used: Vec<Arc<What>> = self.widget.given.iter().map(|g| g.what.clone()).collect();
        let mut given = used.clone();
        let mut ask = self.widget.draft.trim().to_string();
        if ask.is_empty() {
            // Copied words with nothing written to them are the question.
            let words = given.iter().position(|g| matches!(**g, What::Text { .. }));
            let Some(at) = words else {
                return;
            };
            if let What::Text { text, .. } = &*given.remove(at) {
                ask = text.clone();
            }
        }
        let provider = self.widget_provider();
        if !self.provider_ready(provider) {
            self.widget.note =
                t(lang, "키가 없습니다. 설정에서 키를 넣으면 쓸 수 있습니다.").to_string();
            return;
        }
        // Not in the talk either: it is kept in a file.
        let secrets = self.assist_secrets();
        let mut hid = false;
        if let Some(hidden) = crate::assist::hide_keys(&ask, &secrets) {
            (ask, hid) = (hidden, true);
        }
        let model = self.config.model_for(provider);
        let (req, rest) = self.widget_request(&ask, &given);
        hid |= given.iter().any(|g| match &**g {
            What::Text { text, .. } => crate::assist::hide_keys(text, &secrets).is_some(),
            _ => false,
        });
        if let Some(why) = self.past_budget_with(&req, Self::widget_unseen(&rest), ANSWER) {
            self.widget.note = why;
            return;
        }
        let limit = crate::llm::with_retry_room(&req, self.timeout());
        let client = self.client_for(provider);
        let web = self.auto_web(provider, &req);
        let partial = Arc::new(Mutex::new(String::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let looking = Arc::new(AtomicBool::new(false));
        let heard = crate::retry::Heard::new();
        let (tx, rx) = mpsc::channel();
        let (live, stop, news) = (partial.clone(), cancel.clone(), Arc::clone(&heard));
        let looks = Arc::clone(&looking);
        let work = move || {
            crate::retry::listen(&news);
            let mut req = req;
            let cuts = match crate::widgettalk::load_into(&mut req, &rest) {
                Ok(cuts) => cuts,
                Err(why) => {
                    let _ = tx.send(Answered::failed(why));
                    return;
                }
            };
            let (mut usage, mut estimated) = (None, false);
            let found = AtomicBool::new(false);
            let on_search = |begins: bool| {
                looks.store(begins, Ordering::Relaxed);
                // What it said before it asked for a search is no part of the answer.
                if let Ok(mut text) = live.lock() {
                    text.clear();
                }
            };
            let searching = web.as_ref().map(|cfg| crate::autoweb::Searching {
                when: crate::autoweb::When::Asked,
                inner: client.as_ref(),
                cfg,
                stop: &stop,
                found: &found,
                say: &on_search,
            });
            let client: &dyn LlmClient = match &searching {
                Some(searching) => searching,
                None => client.as_ref(),
            };
            let out = crate::liveai::stream_or_why(
                client,
                &req,
                Some(&live),
                &stop,
                &mut usage,
                &mut estimated,
            );
            let _ = tx.send(Answered {
                out: out.map_err(|e| e.to_string()),
                usage,
                estimated,
                searched: found.load(Ordering::Relaxed),
                cuts,
            });
        };
        let thread = std::thread::Builder::new().name("job-widget".to_string());
        if let Err(e) = thread.spawn(work) {
            self.widget.note = e.to_string();
            return;
        }
        if hid {
            self.widget.note = t(
                lang,
                "키로 보이는 글은 가리고 보냈습니다. 키는 설정이나 환경 변수에 넣으세요.",
            )
            .to_string();
        }
        let id = self.widget.talks.last().map_or(1, |talk| talk.id + 1);
        let searched = self.widget_rests_on_web(&given);
        self.widget.talks.push(Talk {
            id,
            ask,
            answer: String::new(),
            end: End::Asked,
            provider,
            model,
            usage: None,
            cost: None,
            estimated: false,
            searched,
            kept: false,
            at: chrono::Local::now().timestamp(),
            with: given.iter().map(|g| g.name(lang)).collect(),
            thread: self.widget.thread,
            given,
        });
        let past = self.widget.talks.len().saturating_sub(KEPT);
        self.widget.talks.drain(..past);
        self.widget.shown = self.widget.talks.len() - 1;
        self.forget_old_given();
        self.widget.job = Some(Job {
            talk: id,
            used,
            rx,
            partial,
            cancel,
            started: Instant::now(),
            timeout: limit,
            heard,
            looking,
        });
    }

    /// As if the question on its way had been waited for as long as it may take.
    #[cfg(test)]
    pub(crate) fn age_widget_job(&mut self) {
        let job = self.widget.job.as_mut().expect("a question on its way");
        job.started -= job.timeout + Duration::from_secs(1);
        job.heard = crate::retry::Heard::new();
    }

    /// Stops what the widget has running. What came so far stays, and is paid for.
    pub(crate) fn stop_widget(&mut self) {
        if let Some(id) = self.widget_card() {
            self.cancel_node(id);
            return;
        }
        if let Some(job) = self.widget.job.take() {
            self.end_widget_job(job, End::Stopped);
        }
    }

    /// Ends a question whose answer is not waited for; its bill still is.
    fn end_widget_job(&mut self, job: Job, end: End) {
        job.cancel.store(true, Ordering::Relaxed);
        let so_far = job.partial.lock().map(|p| p.clone()).unwrap_or_default();
        if let Some(talk) = self.widget.talks.iter_mut().find(|w| w.id == job.talk) {
            talk.answer = so_far;
            talk.end = end;
        }
        self.widget.late.push(job);
        self.save_widget_talks();
    }

    fn bill_widget(&mut self, talk: u64, answered: &Answered) {
        let Some(talk) = self.widget.talks.iter_mut().find(|w| w.id == talk) else {
            return;
        };
        talk.searched |= answered.searched;
        let Some(used) = answered.usage else {
            return;
        };
        talk.usage = Some(used);
        talk.cost = crate::pricing::cost(&talk.model, &used, chrono::Utc::now());
        talk.estimated = answered.estimated;
    }

    /// Takes in what came for the widget (every frame, the window seen or not).
    pub(crate) fn poll_widget(&mut self) {
        for job in std::mem::take(&mut self.widget.late) {
            match job.rx.try_recv() {
                Ok(answered) => {
                    self.bill_widget(job.talk, &answered);
                    self.save_widget_talks();
                }
                Err(mpsc::TryRecvError::Empty) if job.started.elapsed() < job.timeout * 2 => {
                    self.widget.late.push(job);
                }
                Err(_) => {}
            }
        }
        let Some(job) = self.widget.job.take() else {
            return;
        };
        let lang = self.config.lang;
        let answered = match job.rx.try_recv() {
            Ok(answered) => answered,
            Err(mpsc::TryRecvError::Empty) => {
                if crate::retry::out_of_time(job.started, job.timeout, Some(&job.heard)) {
                    let why = crate::i18n::translated(lang, &LlmError::Timeout.to_string());
                    self.end_widget_job(job, End::Failed(why));
                } else {
                    self.widget.job = Some(job);
                }
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                let why = LlmError::Transport("작업이 중단됨".to_string());
                Answered::failed(why.to_string())
            }
        };
        self.bill_widget(job.talk, &answered);
        let so_far = job.partial.lock().map(|p| p.clone()).unwrap_or_default();
        let Some(talk) = self.widget.talks.iter_mut().find(|w| w.id == job.talk) else {
            return;
        };
        match answered.out {
            Ok(out) => {
                talk.answer = crate::liveai::with_cut_note(out, lang);
                talk.end = End::Told;
                // The next question is written on an empty box; this one is over its answer.
                if self.widget.draft.trim() == talk.ask {
                    self.widget.draft.clear();
                }
                let used = |g: &Given| job.used.iter().any(|u| Arc::ptr_eq(u, &g.what));
                self.widget.given.retain(|g| !used(g));
                let cuts = answered.cuts.iter();
                let cuts = cuts.map(|cut| crate::run::cut_note(lang, cut));
                let cuts = cuts.collect::<Vec<_>>().join(" · ");
                if !cuts.is_empty() {
                    self.widget.note = cuts;
                }
            }
            Err(e) => {
                talk.answer = so_far;
                talk.end = End::Failed(crate::i18n::translated(lang, &e));
            }
        }
        self.save_widget_talks();
    }

    /// The question on show.
    pub(crate) fn widget_shown(&self) -> Option<&Talk> {
        let last = self.widget.talks.len().checked_sub(1)?;
        self.widget.talks.get(self.widget.shown.min(last))
    }

    /// Puts a question and its answer on the canvas as a card.
    pub(crate) fn keep_widget_talk(&mut self, id: u64) {
        let Some(talk) = self.widget.talks.iter_mut().find(|w| w.id == id) else {
            return;
        };
        talk.kept = true;
        let talk = talk.clone();
        let title = self.next_prompt_title();
        // What went along with it goes into the card, which asks for the same thing then.
        let (mut ask, mut files) = (talk.ask, Vec::new());
        for what in &talk.given {
            match &**what {
                What::Text { text, .. } => ask = format!("{ask}\n\n{text}"),
                What::File(path) => files.push(path.clone()),
                What::Picture(img) => {
                    if let Ok(kept) = crate::canvasimage::keep_pixels(img) {
                        files.push(kept.path.display().to_string());
                    }
                }
            }
        }
        self.add_node_in_view(title.clone(), ask);
        let own = self.config.provider;
        if let Some(n) = self.nodes.last_mut() {
            n.output = talk.answer;
            // Its answer is what the card is for (it was one with the answer hidden), and
            // who wrote it decides where it may go (12-27, A5, C3).
            n.set_view(crate::node::CardView::Whole);
            n.made_by = Some(talk.provider);
            n.outside_output = talk.searched;
            n.provider = (talk.provider != own).then_some(talk.provider);
            n.last_usage = talk.usage;
            n.last_cost = talk.cost;
            n.attachments = files;
        }
        self.mark_dirty();
        let lang = self.config.lang;
        self.widget.note =
            t(lang, "캔버스에 '{title}' 노드로 넣었습니다.").replace("{title}", &title);
        self.save_widget_talks();
    }

    // ── From other programs ─────────────────────────────────────────

    /// Once a frame, the window seen or not: its key, and what a person who is not looking
    /// is told.
    pub(crate) fn tend_widget(&mut self, ctx: &egui::Context) {
        self.tend_widget_key(ctx);
        self.tend_news(ctx);
    }

    fn tend_widget_key(&mut self, ctx: &egui::Context) {
        #[cfg(all(windows, not(test)))]
        if self.widget.key_for.as_deref() != Some(self.config.widget.key.as_str()) {
            let key = self.config.widget.key.clone();
            // Let go first: the same key can be asked for again.
            self.widget.hotkey = None;
            self.widget.key_taken = false;
            let wake = ctx.clone();
            let wake = move || wake.request_repaint_of(ViewportId::ROOT);
            let (clip, read) = (self.config.widget.clip, crate::hotkey::copied);
            self.widget.hotkey = crate::hotkey::listen(&key, clip, read, wake);
            self.widget.key_for = Some(key);
        }
        let Some(key) = &self.widget.hotkey else {
            return;
        };
        key.take_copied(self.config.widget.clip);
        for heard in key.rx.try_iter().collect::<Vec<_>>() {
            match heard {
                crate::hotkey::Heard::Taken => {
                    self.widget.key_taken = true;
                    // The settings of the widget say so too, but only who opens them saw why
                    // the key did nothing.
                    self.status = t(
                        self.config.lang,
                        "위젯 단축키 {key}은(는) 다른 프로그램이 쓰고 있어 듣지 못합니다. 위젯 설정에서 다른 키를 고르세요.",
                    )
                    .replace("{key}", &self.config.widget.key);
                    self.tell(&self.status.clone());
                }
                crate::hotkey::Heard::Pressed(copied) => self.call_widget(ctx, copied),
            }
        }
    }

    /// Its key was pressed somewhere: it opens with what was copied, or goes when it is what
    /// the person has in front of them.
    fn call_widget(&mut self, ctx: &egui::Context, copied: Option<crate::hotkey::Clip>) {
        let front = ctx.input(|i| {
            let own = i.raw.viewports.get(&widget_window());
            own.is_some_and(|v| v.focused == Some(true) && v.minimized != Some(true))
        });
        if self.config.widget.open && front {
            self.close_widget();
            return;
        }
        self.open_widget();
        self.widget.raise = true;
        let what = match copied {
            Some(crate::hotkey::Clip::Text(text)) => {
                let own = self.widget.copied == Some(hash_of(text.trim()));
                (!own).then(|| What::copied(&text))
            }
            Some(crate::hotkey::Clip::Picture(img)) => Some(What::picture(&img)),
            None => None,
        };
        if let Some(what) = what {
            // Something else was copied: it is about that now, and what lay here for the
            // last call goes.
            self.widget.card = None;
            let back = self.widget.given.iter().find_map(|g| g.called);
            let back = back.unwrap_or(self.widget.thread);
            self.widget.given.retain(|g| g.called.is_none());
            self.new_widget_talk();
            self.give_widget(what);
            if let Some(given) = self.widget.given.last_mut() {
                given.called = Some(back);
            }
            self.widget.focus = 3;
        }
        // With the big window put away no window is drawn, and none could open (eframe runs
        // the logic alone then).
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// Something for a person who may not be looking: a run ended or did not start.
    pub(crate) fn tell(&mut self, text: &str) {
        let text = crate::assist::one_line(text, 240);
        if self.config.widget.open {
            self.widget.note = text.clone();
        }
        self.widget.news = Some((text, None));
    }

    fn tend_news(&mut self, ctx: &egui::Context) {
        let waiting = self.waiting_for_person();
        let new = waiting.iter().find(|id| !self.widget.waited.contains(id));
        if let Some(id) = new.copied() {
            let title = self.nodes.iter().find(|n| n.id == id).map(|n| &n.title);
            let what = t(self.config.lang, "승인 대기 중");
            let text = format!("{what}: {}", title.map_or("", |title| title));
            self.widget.news = Some((text, Some(id)));
        }
        self.widget.waited = waiting;
        if let Some(id) = self.widget.runs.filter(|id| !self.widget_card_runs(*id)) {
            self.widget.runs = None;
            // The end of a run of many tells more; what the person stopped is no news.
            if let Some(n) = self.nodes.iter().find(|n| n.id == id)
                && self.widget.news.is_none()
                && !crate::node::is_stopped_by_person(&n.output)
            {
                let end = if crate::node::is_failed_output(&n.output) {
                    "실패"
                } else {
                    "완료"
                };
                let text = format!("{}: {}", n.title, t(self.config.lang, end));
                self.widget.news = Some((text, Some(id)));
            }
        }
        if let Some((text, card)) = self.widget.news.take() {
            let seen = ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)));
            if self.config.widget.notify && !seen {
                let window = self.file_dialogs.parent();
                if crate::toast::show(ctx, window, &text) {
                    self.widget.news_card = card;
                }
            }
        }
        if crate::toast::clicked() {
            put_big_away(ctx, false);
            if let Some(id) = self.widget.news_card.take() {
                self.show_waiting_node(id);
            }
        }
        if let Some(left) = crate::toast::tend() {
            ctx.request_repaint_after(left);
        }
    }

    // ── The window ──────────────────────────────────────────────────

    pub(crate) fn render_widget(&mut self, ctx: &egui::Context) {
        if !self.config.widget.open {
            return;
        }
        let lang = self.config.lang;
        self.load_widget_talks();
        let called = std::mem::take(&mut self.widget.called);
        let stands = self.widget.start.is_some();
        let raise = stands && std::mem::take(&mut self.widget.raise);
        if self.widget.raise {
            ctx.request_repaint();
        }
        let start = *self.widget.start.get_or_insert_with(|| {
            let size = sized(self.config.widget.size);
            let points = ctx.pixels_per_point();
            let left = if let Some(px) = self.config.widget.at_px {
                let (at, wide) = (px.map(|v| v as f32), size.map(|v| v * points));
                let to = reachable(at, wide, |p| on_a_screen(p, 1.0)).then_some(px);
                self.widget.way = to.map(|to| Way { to, sent: 0 });
                to.map(|to| to.map(|v| v as f32 / points))
            } else {
                // Left by a version that kept points only.
                let left = self.config.widget.at;
                left.filter(|at| reachable(*at, size, |p| on_a_screen(p, points)))
            };
            Start {
                at: left.or_else(|| Some(corner_of(screen_of(ctx)?, size))),
                size,
                active: called,
            }
        });
        let mut window = egui::ViewportBuilder::default()
            .with_title(t(lang, "바탕화면 위젯"))
            .with_inner_size(start.size)
            .with_min_inner_size(MIN)
            .with_decorations(false)
            .with_taskbar(false)
            .with_active(start.active)
            .with_window_level(if self.config.widget.on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            });
        if let Some(at) = start.at {
            window = window.with_position(at);
        }
        crate::gui::own_window(
            ctx,
            widget_window(),
            window,
            palette(self.config.theme).window,
            |vui, class| {
                let vctx = &vui.ctx().clone();
                let pal = palette(self.config.theme);
                let border = mix(pal.window, vui.visuals().text_color(), 0.22);
                let frame = egui::Frame::new()
                    .fill(pal.window)
                    .stroke(Stroke::new(1.0, border))
                    .inner_margin(Margin::same(10));
                let mut acts = Vec::new();
                egui::CentralPanel::default()
                    .frame(frame)
                    .show(vui, |ui| self.widget_body(ui, &pal, &mut acts));
                // Inside the big window (no windows of its own there) it is moved by that one.
                if class != egui::ViewportClass::EmbeddedWindow {
                    self.widget_edges(vctx);
                    self.widget_place(vctx);
                    let dropped = vctx.input(|i| i.raw.dropped_files.clone());
                    for file in dropped {
                        self.give_widget(What::File(file.path().display().to_string()));
                    }
                    // Called again while it is open, it is brought up.
                    if raise || (called && stands) {
                        vctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        vctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    let closed = vctx.input(|i| i.viewport().close_requested());
                    if closed || self.widget_key(vctx) {
                        acts.push(Act::Close);
                    }
                }
                for act in acts {
                    self.widget_do(vctx, act);
                }
                if std::mem::take(&mut self.widget.asks_big) {
                    put_big_away(vctx, false);
                }
            },
        );
    }

    /// It alone, as its own window shows it.
    #[cfg(test)]
    pub(crate) fn draw_widget_alone(&mut self, ui: &mut egui::Ui) {
        let pal = palette(self.config.theme);
        let frame = egui::Frame::new()
            .fill(pal.window)
            .inner_margin(Margin::same(10));
        let mut acts = Vec::new();
        egui::CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| self.widget_body(ui, &pal, &mut acts));
        for act in acts {
            self.widget_do(ui.ctx(), act);
        }
    }

    /// Whether its own key was pressed in its window. Keys go to the window that has them,
    /// and the big one's commands never saw it: F9 opened it and did not close it (12-27,
    /// C1).
    pub(crate) fn widget_key(&mut self, ctx: &egui::Context) -> bool {
        self.keys.map.follow(&self.config.keymap);
        let map = &self.keys.map;
        let is_it = |e: &egui::Event| match e {
            egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => {
                let chord = crate::commands::Chord::pressed(*key, *modifiers);
                let spec = map.command_of(chord).filter(|_| !chord.is_plain());
                spec.is_some_and(|s| s.cmd == crate::commands::Cmd::Widget)
            }
            _ => false,
        };
        ctx.input(|i| i.events.iter().any(is_it))
    }

    /// It has no frame of the system's: its border is taken hold of here.
    fn widget_edges(&self, ctx: &egui::Context) {
        let window = ctx.content_rect();
        let Some(way) = ctx
            .pointer_hover_pos()
            .and_then(|p| edge_at(window, p))
            .filter(|_| !egui::Popup::is_any_open(ctx))
        else {
            return;
        };
        ctx.set_cursor_icon(edge_cursor(way));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(way));
        }
    }

    /// Where it was left, for the next start.
    fn widget_place(&mut self, ctx: &egui::Context) {
        let (outer, inner, away) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.minimized == Some(true))
        });
        let (Some(outer), Some(inner)) = (outer, inner) else {
            return;
        };
        if away || inner.width() < 1.0 {
            return;
        }
        let points = ctx.pixels_per_point();
        let px = dots(outer.min, points);
        if let Some(way) = &mut self.widget.way {
            if let Some(to) = way.next(px, points) {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to));
                ctx.request_repaint();
                return;
            }
            self.widget.way = None;
        }
        let near = |a: Option<[f32; 2]>, b: [f32; 2]| {
            a.is_some_and(|a| (a[0] - b[0]).abs() < 1.0 && (a[1] - b[1]).abs() < 1.0)
        };
        let at = [outer.min.x.round(), outer.min.y.round()];
        let size = [inner.width().round(), inner.height().round()];
        let prefs = &mut self.config.widget;
        let same = prefs.at_px == Some(px) || prefs.at_px.is_some() && near(prefs.at, at);
        if !same || !near(prefs.size, size) {
            (prefs.at, prefs.at_px, prefs.size) = (Some(at), Some(px), Some(size));
            self.mark_app_changed();
        }
    }

    fn widget_do(&mut self, ctx: &egui::Context, act: Act) {
        // The next word goes on in the box, whatever was pressed for this one.
        if matches!(act, Act::Go | Act::Stop) {
            self.widget.focus = 2;
        }
        match act {
            Act::Go => self.run_widget(),
            Act::Stop => self.stop_widget(),
            Act::Copy(text) => {
                self.widget.copied = Some(hash_of(text.trim()));
                ctx.copy_text(text);
            }
            Act::Keep(id) => self.keep_widget_talk(id),
            Act::See(id) => {
                self.selected = [id].into_iter().collect();
                self.focus_node(id);
                put_big_away(ctx, false);
            }
            Act::Show(at) => self.widget.shown = at,
            Act::Pick(card) => {
                self.widget.note.clear();
                self.widget.card = card.map(|id| (self.extras.doc_id.clone(), id));
                self.widget.focus = 3;
            }
            Act::Ai(to) => {
                self.config.widget.provider = to;
                self.widget.note.clear();
                self.mark_app_changed();
            }
            Act::Quick(quick) => {
                // What is asked next is typed without another press.
                self.widget.focus = 2;
                self.quick_widget(quick);
            }
            Act::Attach => {
                let lang = self.config.lang;
                let ask = crate::filedialog::FileFor::WidgetFiles;
                self.file_dialogs.ask_over(ask, lang, front_window());
            }
            Act::TakeOut(at) => {
                if at < self.widget.given.len() {
                    let out = self.widget.given.remove(at);
                    // What the key brought was not meant: the talk before it goes on.
                    let new = self.widget.thread;
                    let begun = self.widget.talks.iter().any(|talk| talk.thread == new);
                    if let Some(thread) = out.called.filter(|_| !begun) {
                        self.widget.thread = thread;
                    }
                }
                self.widget.focus = 2;
            }
            Act::NewTalk => {
                self.new_widget_talk();
                self.widget.focus = 2;
            }
            Act::StopRun => {
                self.cancel_all();
                self.widget.note = crate::assist::one_line(&self.status, 240);
            }
            Act::Key(key) => {
                self.config.widget.key = key.to_string();
                // The same one again: it may be free by now.
                self.widget.key_for = None;
                self.mark_app_changed();
            }
            Act::Clip(on) => {
                self.config.widget.clip = on;
                self.mark_app_changed();
            }
            Act::Notify(on) => {
                self.config.widget.notify = on;
                self.mark_app_changed();
            }
            Act::KeepTalks(on) => self.keep_widget_talks(on),
            Act::ClearTalks => {
                let armed = |at: Instant| at.elapsed() < ARMED;
                if self.widget.clear_armed.is_some_and(armed) {
                    self.widget.clear_armed = None;
                    self.widget.focus = 2;
                    self.clear_widget_talks();
                } else {
                    self.widget.clear_armed = Some(Instant::now());
                }
            }
            Act::Settings => {
                self.open_ai_settings();
                put_big_away(ctx, false);
            }
            Act::Top => {
                self.config.widget.on_top = !self.config.widget.on_top;
                self.mark_app_changed();
            }
            Act::Big(away) => put_big_away(ctx, away),
            Act::Close => self.close_widget(),
        }
    }

    fn widget_body(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        self.widget_header(ui, pal, acts);
        self.widget_picks(ui, acts);
        if self.run_progress(ui, pal, None) {
            acts.push(Act::StopRun);
        }
        ui.add_space(2.0);
        self.widget_box(ui, pal, acts);
        if self.widget_card().is_none() {
            self.widget_quick(ui, pal, acts);
        }
        if !self.widget.note.is_empty() {
            mark_line(ui, Icon::Info, subtle_ink(), &self.widget.note);
        }
        ui.add_space(4.0);
        self.widget_result(ui, pal, acts);
    }

    /// What it is, and what is done with the window. The free part of the row moves it.
    fn widget_header(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 28.0));
        let grip = ui.interact(
            row,
            ui.scope_id().with("widget-grip"),
            Sense::click_and_drag(),
        );
        if grip.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (icon, _) = ui.allocate_exact_size(vec2(18.0, 28.0), Sense::hover());
            let icon = Rect::from_center_size(icon.center(), vec2(15.0, 15.0));
            paint_icon(ui.painter(), icon, Icon::Sparkle, line(pal));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, pal, Icon::Close, t(lang, "위젯 닫기")).clicked() {
                    acts.push(Act::Close);
                }
                let away = big_is_away(ui.ctx());
                let (icon, label) = if away {
                    (Icon::Expand, t(lang, "큰 창 열기"))
                } else {
                    (Icon::Collapse, t(lang, "큰 창 내려놓기 (위젯만 남김)"))
                };
                if icon_button(ui, pal, icon, label).clicked() {
                    acts.push(Act::Big(!away));
                }
                let on_top = self.config.widget.on_top;
                let (icon, label) = if on_top {
                    (Icon::Pin, t(lang, "항상 위에 있음 · 누르면 풉니다"))
                } else {
                    (Icon::PinOff, t(lang, "다른 창 위에 항상 두기"))
                };
                if icon_button(ui, pal, icon, label).clicked() {
                    acts.push(Act::Top);
                }
                let gear = icon_button(ui, pal, Icon::Gear, t(lang, "위젯 설정"));
                egui::Popup::menu(&gear)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.widget_settings(ui, pal, acts));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let name = bold(RichText::new("Symphony Canvas").size(TEXT_SMALL + 0.5));
                    ui.add(egui::Label::new(name).truncate().selectable(false));
                });
            });
        });
    }

    /// What is run (a question of its own, or a card), and by which AI.
    fn widget_picks(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let card = self.widget_card();
        let node = card.and_then(|id| self.nodes.iter().find(|n| n.id == id));
        let what = match node {
            Some(n) => n.title.clone(),
            None => t(lang, "빠른 질문").to_string(),
        };
        let named = |p: Provider, model: String| match p {
            // The demo answers by itself: the model that is set is not asked.
            Provider::Mock => p.label(lang).to_string(),
            _ => format!("{} · {model}", p.short()),
        };
        let ai = match node {
            Some(n) if n.mode.calls_provider() => named(self.node_provider(n), self.node_model(n)),
            Some(n) => t(lang, n.mode.label()).to_string(),
            None => {
                let p = self.widget_provider();
                named(p, self.config.model_for(p))
            }
        };
        let font = egui::FontId::proportional(TEXT_SMALL);
        // The first has what it needs up to a half; the AI, all that is left.
        let whole = ui.available_width();
        let cut = |ui: &egui::Ui, s: &str, wide: f32| {
            crate::gui::cut_text(ui.painter(), s, wide.max(50.0), &font)
        };
        ui.horizontal(|ui| {
            let what =
                RichText::new(format!("{} ⏷", cut(ui, &what, whole / 2.0 - 34.0))).size(TEXT_SMALL);
            let pick = ui.menu_button(what, |ui| self.widget_cards(ui, card, acts));
            pick.response
                .on_hover_text(t(lang, "바로 물어보거나, 캔버스의 노드를 골라 실행합니다"));
            let mark = if card.is_some() { 4.0 } else { 40.0 };
            let ai_cut = cut(ui, &ai, ui.available_width() - mark);
            if card.is_some() {
                ui.label(subtle(ai_cut).size(TEXT_SMALL)).on_hover_text(ai);
                return;
            }
            ui.menu_button(
                RichText::new(format!("{ai_cut} ⏷")).size(TEXT_SMALL),
                |ui| match self.ai_menu(ui, self.config.widget.provider) {
                    Some(crate::assistui::AiPick::Ai(to)) => acts.push(Act::Ai(to)),
                    Some(crate::assistui::AiPick::Settings) => acts.push(Act::Settings),
                    None => {}
                },
            );
        });
    }

    /// The canvas's cards to choose from.
    fn widget_cards(&self, ui: &mut egui::Ui, card: Option<usize>, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        ui.set_width(250.0);
        let own = egui::Button::selectable(card.is_none(), t(lang, "빠른 질문"));
        if ui.add(own).clicked() {
            acts.push(Act::Pick(None));
            ui.close();
        }
        ui.separator();
        let cards: Vec<usize> = (0..self.nodes.len())
            .filter(|i| self.nodes[*i].mode != NodeMode::Unknown)
            .collect();
        if cards.is_empty() {
            ui.label(subtle(t(lang, "캔버스에 노드가 없습니다")));
            return;
        }
        let high = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("widget-cards")
            .max_height(260.0)
            .show_rows(ui, high, cards.len(), |ui, rows| {
                for i in rows {
                    let n = &self.nodes[cards[i]];
                    let row = egui::Button::selectable(card == Some(n.id), n.title.as_str())
                        .truncate()
                        .min_size(vec2(ui.available_width(), high));
                    if ui.add(row).on_hover_text(t(lang, n.mode.label())).clicked() {
                        acts.push(Act::Pick(Some(n.id)));
                        ui.close();
                    }
                }
            });
    }

    /// The question, or the card's prompt, and its button.
    fn widget_box(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let busy = self.widget_busy();
        let card = self.widget_card();
        let at = card.and_then(|id| self.nodes.iter().position(|n| n.id == id));
        let id = egui::Id::unique(("widget-input", card));
        let focused = ui.memory(|m| m.has_focus(id));
        let words = |g: &Given| matches!(&*g.what, What::Text { .. });
        let hint = self.widget_hint();
        let ready = match at {
            Some(at) => !self.nodes[at].lacks_prompt(),
            None => !self.widget.draft.trim().is_empty() || self.widget.given.iter().any(words),
        };
        let due = std::mem::take(&mut self.widget.due);
        // Files held over it: they can be let go here.
        let over = at.is_none() && ui.input(|i| !i.raw.hovered_files.is_empty());
        let edge = if focused || over {
            line(pal)
        } else {
            mix(pal.window, ui.visuals().text_color(), 0.28)
        };
        let fill = ui.visuals().extreme_bg_color;
        egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(if focused { 1.6 } else { 1.0 }, edge))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin {
                left: 10,
                right: 6,
                top: 7,
                bottom: 5,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if at.is_none() {
                    self.widget_given(ui, pal, acts);
                }
                if std::mem::take(&mut self.widget.to_end) {
                    let end = egui::text::CCursor::new(self.widget.draft.chars().count());
                    let mut state =
                        egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                    let end = egui::text::CCursorRange::one(end);
                    state.cursor.set_char_range(Some(end));
                    state.store(ui.ctx(), id);
                }
                let before = at.map(|at| self.nodes[at].prompt.clone());
                let text = match at {
                    Some(at) => &mut self.nodes[at].prompt,
                    None => &mut self.widget.draft,
                };
                let resp = egui::ScrollArea::vertical()
                    .id_salt("widget-input-scroll")
                    .max_height(96.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .id(id)
                                .frame(egui::Frame::NONE)
                                .font(egui::FontId::proportional(TEXT))
                                .hint_text(hint)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                // Enter runs; a new line is Shift+Enter.
                                .return_key(egui::KeyboardShortcut::new(
                                    egui::Modifiers::SHIFT,
                                    Key::Enter,
                                )),
                        )
                    })
                    .inner;
                if self.widget.focus > 0 {
                    self.widget.focus -= 1;
                    resp.request_focus();
                    ui.ctx().request_repaint();
                }
                if let (Some(at), Some(before)) = (at, before) {
                    // What is typed in a card's prompt is one step to undo. Asked after the focus
                    // is given: a frame later it is no longer new.
                    let armed = self.focus_snap.is_some() || resp.gained_focus();
                    self.settle_text_undo(resp.gained_focus(), resp.changed());
                    if resp.changed() {
                        let id = self.nodes[at].id;
                        let here = |app: &App| Some((id, app.undo_serial, app.undo.len()));
                        // The box keeps its cursor while the canvas in the other window makes
                        // a step: what is typed after that is one of its own (12-27, C4).
                        if !armed && self.widget.typed != here(self) {
                            let now = std::mem::replace(&mut self.nodes[at].prompt, before);
                            let snap = self.snap_here();
                            self.nodes[at].prompt = now;
                            self.push_snap(snap);
                        }
                        self.widget.typed = here(self);
                        self.mark_dirty();
                    }
                }
                let enter = resp.has_focus() && ui.input(crate::assistui::plain_enter);
                // Ctrl+Enter runs it from anywhere in its window. Inside the big one those
                // keys are the canvas's.
                let own_window = !ui.ctx().embed_viewports();
                let from_here =
                    resp.has_focus() || (own_window && !egui::Popup::is_any_open(ui.ctx()));
                let enter = enter || (from_here && ui.input(ctrl_enter));
                // A copied picture (the clipboard had no words).
                if at.is_none() && from_here {
                    let pasted = |e: &egui::Event| match e {
                        egui::Event::PasteImage(img) => Some(img.clone()),
                        _ => None,
                    };
                    let img = ui.input(|i| i.events.iter().find_map(pasted));
                    if let Some(img) = img {
                        self.give_widget(What::picture(&img));
                    }
                }
                if enter && !busy {
                    self.widget.due = true;
                    ui.ctx().request_repaint();
                }
                // Up in an empty box brings the last question back, to be asked changed.
                if at.is_none()
                    && resp.has_focus()
                    && self.widget.draft.is_empty()
                    && ui.input(|i| i.key_pressed(Key::ArrowUp))
                    && let Some(last) = self.widget.talks.last()
                {
                    self.widget.draft = last.ask.clone();
                }
                if due && ready {
                    acts.push(Act::Go);
                }
                ui.horizontal(|ui| {
                    // Its own keys, put in here: named in the text, they were shown as what the
                    // person made of the canvas's keys of that name.
                    let shown = |keys| crate::commands::Chord::parse(keys).map(|c| c.shown());
                    let ctrl = shown("Ctrl+Enter").unwrap_or_default();
                    let shift = shown("Shift+Enter").unwrap_or_default();
                    let keys = t(lang, "{run} 실행 · {line} 줄 바꿈")
                        .replace("{run}", &format!("Enter·{ctrl}"))
                        .replace("{line}", &shift);
                    let keys = subtle(keys);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if busy {
                            if send_button(ui, pal, Icon::Stop, t(lang, "중지"), true).clicked() {
                                acts.push(Act::Stop);
                            }
                        } else if send_button(ui, pal, Icon::Play, t(lang, "실행"), ready).clicked()
                        {
                            acts.push(Act::Go);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if at.is_none() {
                                let tip = t(
                                    lang,
                                    "파일을 붙입니다. 끌어다 놓아도 되고, 그림은 Ctrl+V로도 붙습니다",
                                );
                                if plain_button(ui, "＋", t(lang, "파일 추가"), tip, true) {
                                    acts.push(Act::Attach);
                                }
                            }
                            ui.add(egui::Label::new(keys.size(TEXT_SMALL)).truncate());
                        });
                    });
                });
            });
    }

    /// What the empty box says.
    pub(crate) fn widget_hint(&self) -> &'static str {
        let lang = self.config.lang;
        let card = self.widget_card();
        match card.and_then(|id| self.nodes.iter().find(|n| n.id == id)) {
            Some(card) => t(lang, card.mode.prompt_hint_key()),
            None if !self.widget.given.is_empty() => {
                t(lang, "무엇을 할지 적거나 아래 단추를 누르세요")
            }
            None if !self.widget_past().is_empty() => t(lang, "이어서 물어보세요"),
            None => t(lang, "무엇이든 물어보세요"),
        }
    }

    /// What goes along with the next question, each with a button that takes it out.
    fn widget_given(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        if self.widget.given.is_empty() {
            return;
        }
        let lang = self.config.lang;
        egui::ScrollArea::vertical()
            .id_salt("widget-given")
            .max_height(78.0)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, given) in self.widget.given.iter_mut().enumerate() {
                    if let (What::Picture(img), None) = (&*given.what, &given.thumb) {
                        let [w, h] = img.size;
                        let long = w.max(h).max(1);
                        let fit = |side: usize| (side * 44 / long).max(1);
                        let small = crate::widgettalk::smaller(img, [fit(w), fit(h)]);
                        let look = egui::TextureOptions::LINEAR;
                        given.thumb = Some(ui.ctx().load_texture("widget-given", small, look));
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        match &given.thumb {
                            Some(tex) => {
                                egui::Image::new(tex)
                                    .fit_to_exact_size(r.size())
                                    .paint_at(ui, r);
                            }
                            None => {
                                let icon = match &*given.what {
                                    What::Text { answer: true, .. } => Icon::Chat,
                                    What::Text { .. } => Icon::Copy,
                                    _ => Icon::Doc,
                                };
                                let r = Rect::from_center_size(r.center(), vec2(14.0, 14.0));
                                paint_icon(ui.painter(), r, icon, line(pal));
                            }
                        }
                        let font = egui::FontId::proportional(TEXT_SMALL);
                        let room = ui.available_width() - 34.0;
                        let name = given.what.name(lang);
                        let cut = crate::gui::cut_text(ui.painter(), &name, room.max(40.0), &font);
                        ui.label(RichText::new(cut).size(TEXT_SMALL))
                            .on_hover_text(given.what.peek(lang));
                        // Words can be long to look at under the pointer: the first of them.
                        if plain_button(ui, "×", t(lang, "첨부 빼기"), &name, true) {
                            acts.push(Act::TakeOut(i));
                        }
                    });
                }
            });
    }

    /// Ready questions, and a new conversation when the next question would go on from one.
    fn widget_quick(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let free = self.widget.job.is_none();
        let past = self.widget_past().len();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = vec2(7.0, 2.0);
            let font = egui::FontId::proportional(TEXT_SMALL);
            // What is left for the row of all of them and for the new conversation.
            let end = ui.max_rect().right() - 34.0 - if past > 0 { 30.0 } else { 0.0 };
            for quick in QUICK {
                let name = quick.name(lang);
                let wide = crate::gui::text_width(ui.painter(), name, &font) + 14.0;
                // One that does not fit is in the menu.
                if ui.cursor().left() + wide > end {
                    continue;
                }
                let b = egui::Button::new(RichText::new(name).size(TEXT_SMALL));
                if ui.add_enabled(free, b).clicked() {
                    acts.push(Act::Quick(quick));
                }
            }
            ui.add_enabled_ui(free, |ui| {
                let more = ui.menu_button(RichText::new("⏷").size(TEXT_SMALL), |ui| {
                    let keep = !self.widget.draft.trim().is_empty();
                    crate::phrases::menu(ui, lang, &self.config.presets, keep)
                });
                more.response.on_hover_text(t(lang, "문구 넣기"));
                let picked = more.inner.flatten().map(Quick::Phrase);
                acts.extend(picked.map(Act::Quick));
            });
            if past > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let new = icon_button(ui, pal, Icon::NewPage, t(lang, "새 대화"));
                    let tip = t(
                        lang,
                        "다음 질문에 앞 대화 {n}개를 함께 보냅니다. 누르면 새로 시작합니다",
                    );
                    let tip = tip.replace("{n}", &past.to_string());
                    if new.on_hover_text(tip).clicked() {
                        acts.push(Act::NewTalk);
                    }
                });
            }
        });
    }

    /// Its own settings.
    fn widget_settings(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let window = ui.ctx().content_rect().size();
        ui.set_width((window.x - 40.0).clamp(200.0, 280.0));
        let prefs = &self.config.widget;
        let switch = |ui: &mut egui::Ui, on: bool, label: &str, tip: &str| {
            let mut now = on;
            let changed = crate::gui::switch_row(ui, pal, &mut now, label, tip).changed();
            changed.then_some(now)
        };
        egui::ScrollArea::vertical()
            .id_salt("widget-settings")
            // Without the second it stays as low as it opened when a line comes in.
            .max_height((window.y - 70.0).max(120.0))
            .min_scrolled_height((window.y - 70.0).max(120.0))
            .show(ui, |ui| {
                if cfg!(windows) {
                    ui.label(t(lang, "어디서나 부르는 키"));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        for key in crate::hotkey::KEYS.into_iter().chain([""]) {
                            let name = if key.is_empty() { t(lang, "끔") } else { key };
                            let name = RichText::new(name).size(TEXT_SMALL);
                            let row = egui::Button::selectable(prefs.key == key, name);
                            if ui.add(row).clicked() {
                                acts.push(Act::Key(key));
                            }
                        }
                    });
                    if self.widget.key_taken {
                        let why = t(
                            lang,
                            "다른 프로그램이 쓰고 있는 키입니다. 다른 키를 고르세요.",
                        );
                        mark_line(ui, Icon::Warn, crate::theme::warn_ink(ui), why);
                    }
                    let on = switch(
                        ui,
                        prefs.clip,
                        t(lang, "복사해 둔 것도 가져오기"),
                        t(
                            lang,
                            "그 키로 열 때 새로 복사한 글이나 그림을 질문 칸에 붙여 보여 줍니다. 실행을 눌러야 AI로 보냅니다. 비밀번호 관리 프로그램이 복사한 것은 가져오지 않습니다.",
                        ),
                    );
                    acts.extend(on.map(Act::Clip));
                    let on = switch(
                        ui,
                        prefs.notify,
                        t(lang, "실행이 끝나면 알림"),
                        t(
                            lang,
                            "전체·선택 실행이 끝나거나 승인을 기다릴 때, 이 앱을 보고 있지 않으면 Windows 알림을 띄웁니다.",
                        ),
                    );
                    acts.extend(on.map(Act::Notify));
                }
                let tip = t(
                    lang,
                    "앱을 껐다 켜도 최근 질문과 답 {n}개가 남습니다. 이 PC에만 저장하고, 끄면 저장한 것을 지웁니다.",
                );
                let tip = tip.replace("{n}", &KEPT.to_string());
                let on = switch(ui, prefs.keep, t(lang, "질문 기록 보관"), &tip);
                acts.extend(on.map(Act::KeepTalks));
                if self.widget.talks.is_empty() {
                    return;
                }
                let armed = |at: Instant| at.elapsed() < ARMED;
                let armed = self.widget.clear_armed.is_some_and(armed);
                let clear = if armed {
                    ui.ctx().request_repaint_after(ARMED);
                    let sure = t(lang, "한 번 더 누르면 기록을 지웁니다");
                    RichText::new(sure).color(crate::theme::warn_ink(ui))
                } else {
                    RichText::new(t(lang, "질문 기록 지우기"))
                };
                if ui.button(clear.size(TEXT_SMALL)).clicked() {
                    acts.push(Act::ClearTalks);
                }
            });
    }

    /// The questions so far, the newest first.
    fn widget_talks(&self, ui: &mut egui::Ui, shown: usize, acts: &mut Vec<Act>) {
        let window = ui.ctx().content_rect().size();
        ui.set_width((window.x - 40.0).clamp(200.0, 320.0));
        let high = ui.spacing().interact_size.y;
        let all = self.widget.talks.len();
        egui::ScrollArea::vertical()
            .id_salt("widget-talks")
            .max_height((window.y - 90.0).clamp(100.0, 320.0))
            .show_rows(ui, high, all, |ui, rows| {
                for at in rows.map(|row| all - 1 - row) {
                    let talk = &self.widget.talks[at];
                    let ask = crate::assist::one_line(&talk.ask, 80);
                    let row = egui::Button::selectable(at == shown, ask)
                        .truncate()
                        .min_size(vec2(ui.available_width(), high));
                    let when = chrono::DateTime::from_timestamp(talk.at, 0).map(|at| {
                        let at = at.with_timezone(&chrono::Local);
                        at.format("%Y-%m-%d %H:%M").to_string()
                    });
                    let tip = format!(
                        "{} · {}\n{}",
                        when.unwrap_or_default(),
                        talk.provider.short(),
                        crate::assist::one_line(&talk.ask, 300)
                    );
                    if ui.add(row).on_hover_text(tip).clicked() {
                        acts.push(Act::Show(at));
                        ui.close();
                    }
                }
            });
    }

    /// What came of it, filling the rest of the window over a row of what is done with it.
    fn widget_result(&mut self, ui: &mut egui::Ui, pal: &Palette, acts: &mut Vec<Act>) {
        let lang = self.config.lang;
        let card = self.widget_card();
        let foot = 30.0;
        let room = (ui.available_height() - foot - ui.spacing().item_spacing.y).max(40.0);
        let live = match card {
            Some(id) => self.streams.get(&id).cloned(),
            None => self.widget.job.as_ref().map(|job| job.partial.clone()),
        };
        let busy = self.widget_busy();
        let live = live.filter(|_| busy);
        let live = live.and_then(|text| text.lock().ok().map(|text| text.clone()));
        let since = match card {
            Some(id) => self.pending.get(&id).map(|job| job.started),
            None => self.widget.job.as_ref().map(|job| job.started),
        };
        let job = self.widget.job.as_ref().filter(|_| card.is_none());
        let looking = job.is_some_and(|job| job.looking.load(Ordering::Relaxed));
        let shown = self.widget.shown.min(self.widget.talks.len().max(1) - 1);
        let talk = self.widget.talks.get(shown).filter(|_| card.is_none());
        let node = card.and_then(|id| self.nodes.iter().find(|n| n.id == id));
        let whole = match (&live, node, talk) {
            (Some(live), ..) => live.clone(),
            (None, Some(_), _) if busy => String::new(),
            (None, Some(n), _) => n.output.clone(),
            (None, None, Some(talk)) => talk.answer.clone(),
            (None, None, None) => String::new(),
        };
        let (part, cut) = crate::cards::window_cut(lang, &whole, live.is_some());
        let hash = hash_of(part);
        if self.widget.read.as_ref().is_none_or(|(h, _)| *h != hash) {
            self.widget.read = Some((hash, crate::filegen::blocks(part)));
        }
        let picture = node.filter(|_| !busy).and_then(|n| n.image_path.clone());
        let used = match (node, talk) {
            (Some(n), _) => n.last_usage.map(|u| (u, n.last_cost, false)),
            (None, Some(talk)) => talk.usage.map(|u| (u, talk.cost, talk.estimated)),
            _ => None,
        };
        let talk = talk.cloned();
        // An answer of a card and one of a question are scrolled each for itself.
        let salt = (card, talk.as_ref().map(|talk| talk.id));
        egui::ScrollArea::vertical()
            .id_salt(("widget-result", salt))
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, false])
            .stick_to_bottom(busy)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if let Some(talk) = &talk {
                    let ask = crate::assist::one_line(&talk.ask, 200);
                    let ask = egui::Label::new(subtle(ask).size(TEXT_SMALL)).truncate();
                    ui.add(ask).on_hover_text(&talk.ask);
                    if !talk.with.is_empty() {
                        let with = format!("＋ {}", talk.with.join(", "));
                        let row = egui::Label::new(subtle(&with).size(TEXT_SMALL)).truncate();
                        ui.add(row).on_hover_text(&with);
                    }
                }
                if let (Some(id), Some(path)) = (card, &picture) {
                    self.widget_picture(ui, id, path);
                }
                if let Some((_, blocks)) = &self.widget.read {
                    crate::reportview::words(ui, pal, TEXT, blocks);
                }
                if let Some(cut) = cut {
                    ui.label(subtle(cut).size(TEXT_SMALL));
                }
                if card.is_some_and(|id| self.approvals.contains_key(&id)) {
                    // What is approved is read where all of it is seen: on the canvas.
                    let wait = t(lang, "승인 대기 중");
                    mark_line(ui, Icon::Warn, crate::theme::warn_ink(ui), wait);
                } else if busy {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        let spent = since.map(|s| s.elapsed()).unwrap_or_default();
                        turning(ui.painter(), r.center(), 6.0, spent, line(pal));
                        let secs = format!("{}{}", spent.as_secs(), t(lang, "초"));
                        let what = if looking {
                            t(lang, "웹에서 근거를 찾는 중…")
                        } else {
                            t(lang, "실행 중")
                        };
                        ui.label(subtle(format!("{what} · {secs}")));
                    });
                } else {
                    match talk.as_ref().map(|talk| &talk.end) {
                        Some(End::Failed(why)) => mark_line(ui, Icon::Warn, err_ink(), why),
                        Some(End::Stopped) => {
                            mark_line(ui, Icon::Stop, subtle_ink(), t(lang, "중지했습니다"));
                        }
                        Some(_) => {}
                        None if whole.is_empty() && picture.is_none() => {
                            let hint = if card.is_some() {
                                t(lang, "실행하면 결과가 여기에 나옵니다")
                            } else {
                                t(
                                    lang,
                                    "물어볼 것을 적고 Enter를 누르세요. 답이 여기에 나옵니다.",
                                )
                            };
                            ui.label(subtle(hint));
                        }
                        None => {}
                    }
                }
            });
        let row = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2(row, foot),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if !busy
                    && !whole.trim().is_empty()
                    && icon_button(ui, pal, Icon::Copy, t(lang, "답 복사")).clicked()
                {
                    acts.push(Act::Copy(whole.clone()));
                }
                if let Some(id) = card {
                    let label = t(lang, "캔버스에서 보기");
                    if icon_button(ui, pal, Icon::Nodes, label).clicked() {
                        acts.push(Act::See(id));
                    }
                }
                if let Some(talk) = &talk
                    && !busy
                    && !talk.kept
                    && !talk.answer.trim().is_empty()
                {
                    let label = t(lang, "질문과 답을 캔버스에 노드로 넣기");
                    if icon_button(ui, pal, Icon::AddBox, label).clicked() {
                        acts.push(Act::Keep(talk.id));
                    }
                }
                let all = self.widget.talks.len();
                if card.is_none() && all > 1 && !busy {
                    let (before, after) = (t(lang, "이전 답"), t(lang, "다음 답"));
                    if plain_button(ui, "◀", before, before, shown > 0) {
                        acts.push(Act::Show(shown - 1));
                    }
                    let count = subtle(format!("{}/{all}", shown + 1)).size(TEXT_SMALL);
                    ui.menu_button(count, |ui| self.widget_talks(ui, shown, acts))
                        .response
                        .on_hover_text(t(lang, "지난 질문"));
                    if plain_button(ui, "▶", after, after, shown + 1 < all) {
                        acts.push(Act::Show(shown + 1));
                    }
                }
                if let Some((used, cost, estimated)) = used.filter(|_| !busy) {
                    let about = if estimated { "≈ " } else { "" };
                    let line = format!(
                        "{about}{} · {}",
                        crate::pricing::format_tokens(&used),
                        crate::pricing::format_cost(cost)
                    );
                    let line = egui::Label::new(subtle(line).size(TEXT_SMALL)).truncate();
                    ui.add_space(4.0);
                    ui.add(line);
                }
            },
        );
    }

    fn widget_picture(&mut self, ui: &mut egui::Ui, id: usize, path: &str) {
        let lang = self.config.lang;
        match self.node_textures.load(ui.ctx(), id, path) {
            crate::nodeimage::NodeImage::Ready(tex) => {
                let image = egui::Image::new(&tex).max_width(ui.available_width());
                ui.add(image.corner_radius(CornerRadius::same(6)));
            }
            crate::nodeimage::NodeImage::Loading => {
                ui.label(subtle(t(lang, "(이미지 불러오는 중…)")));
            }
            crate::nodeimage::NodeImage::Missing => {
                ui.label(subtle(t(lang, "(이미지를 찾을 수 없음)")));
            }
        }
    }
}

/// A sign without a frame that is pressed, `name` for who cannot see it.
fn plain_button(ui: &mut egui::Ui, sign: &str, name: &str, tip: &str, on: bool) -> bool {
    let b = egui::Button::new(sign)
        .frame(false)
        .min_size(vec2(22.0, 22.0));
    let r = ui.add_enabled(on, b).on_hover_text(tip);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name));
    r.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    /// F9: made on a second screen with another scale, the window is sent to the dot it was
    /// left at, in that screen's points, and only until it is there.
    #[test]
    fn it_goes_back_to_its_dot_on_a_screen_with_another_scale() {
        // Left at 2600 on a screen at 150%, read by a big window at 100%.
        let to = [2600, 300];
        assert_eq!(dots(pos2(1733.33, 200.0), 1.5), to);
        let mut way = Way { to, sent: 0 };
        let opened = [3900, 450];
        assert_eq!(way.next(opened, 1.5), Some(pos2(2600.0 / 1.5, 200.0)));
        assert_eq!(dots(way.next(opened, 1.5).unwrap(), 1.5), to, "sent again");
        assert_eq!(way.next([2601, 299], 1.5), None);
        // A place it cannot take does not hold it for ever.
        let mut way = Way { to, sent: 0 };
        let sent = std::iter::from_fn(|| way.next(opened, 1.5))
            .take(100)
            .count();
        assert_eq!(sent, usize::from(SENDS));
        // A minus place, of a screen on the left of the main one, is a place too.
        assert_eq!(dots(pos2(-1000.0, 10.0), 1.25), [-1250, 13]);
    }

    /// A window left on a monitor that is gone comes back where it can be reached.
    #[test]
    fn it_opens_where_it_can_be_reached() {
        let one_screen =
            |p: [f32; 2]| (0.0..1920.0).contains(&p[0]) && (0.0..1080.0).contains(&p[1]);
        let size = [360.0, 430.0];
        assert!(reachable([100.0, 100.0], size, one_screen));
        // Half out at the side its header can still be taken hold of; above the top not.
        assert!(reachable([-100.0, 0.0], size, one_screen));
        assert!(!reachable([-300.0, 0.0], size, one_screen));
        assert!(!reachable([100.0, -200.0], size, one_screen));
        assert!(!reachable([2400.0, 100.0], size, one_screen));
        assert!(!reachable([f32::NAN, 0.0], size, |_| true));
        let screen = |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
        };
        let main = screen(0.0, 0.0, 1920.0, 1080.0);
        assert_eq!(corner_of(main, size), [1536.0, 72.0]);
        assert_eq!(corner_of(screen(0.0, 0.0, 300.0, 200.0), size), [0.0, 72.0]);
        // On the screen the big window is on, wherever that is (12-27, D1).
        let left = screen(-2560.0, -200.0, 2560.0, 1440.0);
        assert_eq!(corner_of(left, size), [-384.0, -128.0]);
        let ctx = egui::Context::default();
        let on = |window: Option<Rect>| {
            let mut input = egui::RawInput::default();
            let v = input.viewports.entry(ViewportId::ROOT).or_default();
            v.monitor_size = Some(main.size());
            v.outer_rect = window;
            let mut got = None;
            crate::theme::test_pass(&ctx, input, |c| got = screen_of(c));
            got.expect("a screen")
        };
        assert_eq!(on(None), main);
        // One that is on no screen here still gets a place a screen has.
        let far = on(Some(screen(-90_000.0, 0.0, 800.0, 600.0)));
        assert!(far.width() > 0.0 && far.height() > 0.0);
        assert_eq!(sized(None), SIZE);
        assert_eq!(sized(Some([10.0, 1e9])), [MIN[0], MOST[1]]);
        assert_eq!(sized(Some([f32::INFINITY, 400.0])), SIZE);
    }

    /// In its own window Ctrl+Enter runs what is written with the keyboard nowhere in it (an
    /// answer was just clicked); Enter needs the box. Inside the big window it is not taken
    /// from the canvas, and a menu that is open keeps its keys.
    #[test]
    fn ctrl_enter_works_anywhere_in_its_own_window() {
        let goes = |embedded: bool, modifiers: egui::Modifiers, menu: bool| {
            let ctx = egui::Context::default();
            let (mut app, _frame) = crate::app::tests::headless_app(&ctx);
            app.config.provider = Provider::Mock;
            app.widget.draft = "물음".into();
            ctx.set_embed_viewports(embedded);
            let key = |repeat| egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers,
            };
            let mut runs = 0;
            // Pressed and held down: once.
            for events in [vec![], vec![key(false)], vec![key(true)], vec![], vec![]] {
                let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(SIZE[0], SIZE[1]));
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    if menu {
                        egui::Popup::open_id(ui.ctx(), egui::Id::unique("a menu"));
                    }
                    let mut acts = Vec::new();
                    app.widget_body(ui, &palette(app.config.theme), &mut acts);
                    runs += acts.iter().filter(|a| matches!(a, Act::Go)).count();
                });
                out.textures_delta.clear();
            }
            runs
        };
        let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
        assert_eq!(goes(false, ctrl, false), 1);
        assert_eq!(goes(false, none, false), 0, "Enter by itself");
        assert_eq!(goes(false, ctrl | egui::Modifiers::ALT, false), 0);
        assert_eq!(goes(true, ctrl, false), 0, "in the big window");
        assert_eq!(goes(false, ctrl, true), 0, "a menu is open");
    }

    #[test]
    fn its_border_is_taken_hold_of() {
        let w = Rect::from_min_max(pos2(0.0, 0.0), pos2(300.0, 200.0));
        let at = |x, y| edge_at(w, pos2(x, y));
        assert_eq!(at(150.0, 100.0), None);
        assert_eq!(at(2.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(298.0, 2.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(2.0, 198.0), Some(ResizeDirection::SouthWest));
        assert_eq!(at(298.0, 198.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(2.0, 100.0), Some(ResizeDirection::West));
        assert_eq!(at(298.0, 100.0), Some(ResizeDirection::East));
        assert_eq!(at(150.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(at(150.0, 198.0), Some(ResizeDirection::South));
        assert_eq!(at(320.0, 100.0), None);
    }
}
