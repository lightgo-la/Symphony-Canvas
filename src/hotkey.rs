//! The key that calls the desktop widget from any program (Windows), and what was copied
//! when it was pressed.
//!
//! Windows sends such a key to the thread that asked for it. It has one of its own here:
//! the window's thread may be drawing, and reading a big picture off the clipboard takes a
//! while.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use eframe::egui;

/// The keys that can be picked, the first of them set at the start. Alt+Space and
/// Ctrl+Alt+Space are what other AI programs take, and Ctrl+Shift+Space completes code in
/// many editors: a key taken here does nothing there any more.
pub(crate) const KEYS: [&str; 4] = [
    "Alt+Shift+Space",
    "Ctrl+Shift+Space",
    "Ctrl+Alt+Space",
    "Ctrl+Shift+F9",
];

/// Something copied in another program.
#[derive(Clone, Debug)]
pub(crate) enum Clip {
    Text(String),
    Picture(egui::ColorImage),
}

/// What the key's thread has to say.
#[derive(Clone, Debug)]
pub(crate) enum Heard {
    /// It was pressed, with this on the clipboard since the last time.
    Pressed(Option<Clip>),
    /// Another program has this key.
    Taken,
}

/// The key as it is listened to; let go when dropped.
pub(crate) struct Hotkey {
    pub(crate) rx: Receiver<Heard>,
    /// What is on the clipboard comes along.
    clip: Arc<AtomicBool>,
    #[cfg(windows)]
    thread: Option<(u32, std::thread::JoinHandle<()>)>,
}

impl Hotkey {
    pub(crate) fn take_copied(&self, on: bool) {
        self.clip.store(on, Ordering::Relaxed);
    }

    /// One whose presses a test makes.
    #[cfg(test)]
    pub(crate) fn pretend() -> (Self, std::sync::mpsc::Sender<Heard>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let clip = Arc::new(AtomicBool::new(true));
        let key = Self {
            rx,
            clip,
            #[cfg(windows)]
            thread: None,
        };
        (key, tx)
    }
}

#[cfg(windows)]
impl Drop for Hotkey {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        let Some((id, thread)) = self.thread.take() else {
            return;
        };
        // SAFETY: a message to a thread by its number; one that ended only makes it fail.
        unsafe {
            PostThreadMessageW(id, WM_QUIT, 0, 0);
        }
        // Waited for: the key is free again after it, and may be asked for right away.
        let _ = thread.join();
    }
}

/// `key` as Windows counts it: what is held with it, and the key itself.
#[cfg(windows)]
fn codes(key: &str) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};
    let chord = crate::commands::Chord::parse(key)?;
    let code = match chord.key {
        egui::Key::Space => 0x20,
        k if chord.is_function_key() => 0x6F + k.name()[1..].parse::<u32>().ok()?,
        _ => return None,
    };
    let held = [
        (chord.ctrl, MOD_CONTROL),
        (chord.alt, MOD_ALT),
        (chord.shift, MOD_SHIFT),
    ];
    let held = held.iter().filter(|(on, _)| *on).map(|(_, code)| code);
    Some((held.fold(0, |all, one| all | one), code))
}

/// Listens to `key` until dropped. `read` tells what is on the clipboard; `wake` is called
/// when there is something to hear.
#[cfg(windows)]
pub(crate) fn listen(
    key: &str,
    clip: bool,
    read: fn() -> Option<Clip>,
    wake: impl Fn() + Send + 'static,
) -> Option<Hotkey> {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, WM_HOTKEY, WM_USER,
    };
    let (held, code) = codes(key)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let (began, id) = std::sync::mpsc::channel();
    let clip = Arc::new(AtomicBool::new(clip));
    let with = Arc::clone(&clip);
    let work = move || {
        let none = std::ptr::null_mut();
        let mut msg = MSG::default();
        // SAFETY: messages of this thread alone, read into a struct of its own. The first
        // look makes the thread's queue: nothing can be sent to it before.
        unsafe {
            PeekMessageW(&mut msg, none, WM_USER, WM_USER, PM_NOREMOVE);
            let _ = began.send(GetCurrentThreadId());
            if RegisterHotKey(none, 1, held | MOD_NOREPEAT, code) == 0 {
                let _ = tx.send(Heard::Taken);
                wake();
                return;
            }
            while GetMessageW(&mut msg, none, 0, 0) > 0 {
                if msg.message != WM_HOTKEY {
                    continue;
                }
                let copied = with.load(Ordering::Relaxed).then(read).flatten();
                if tx.send(Heard::Pressed(copied)).is_err() {
                    break;
                }
                wake();
            }
            UnregisterHotKey(none, 1);
        }
    };
    let thread = std::thread::Builder::new().name("hotkey".to_string());
    let thread = thread.spawn(work).ok()?;
    let id = id.recv().ok()?;
    Some(Hotkey {
        rx,
        clip,
        thread: Some((id, thread)),
    })
}

/// What was copied since the last look, but for what its program marks as not to be read
/// (password managers do).
#[cfg(all(windows, not(test)))]
pub(crate) fn copied() -> Option<Clip> {
    use std::sync::atomic::AtomicU32;
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
    static SEEN: AtomicU32 = AtomicU32::new(0);
    // SAFETY: a plain question to the system.
    let now = unsafe { GetClipboardSequenceNumber() };
    if SEEN.swap(now, Ordering::Relaxed) == now || is_secret() {
        return None;
    }
    let mut board = arboard::Clipboard::new().ok()?;
    if let Ok(text) = board.get_text()
        && !text.trim().is_empty()
    {
        return Some(Clip::Text(text));
    }
    let img = board.get_image().ok()?;
    let size = [img.width, img.height];
    // A picture that says another size than it has: `from_rgba_unmultiplied` stops on it.
    (size[0] * size[1] > 0 && size[0] * size[1] * 4 == img.bytes.len())
        .then(|| Clip::Picture(egui::ColorImage::from_rgba_unmultiplied(size, &img.bytes)))
}

/// The marks of programs that copy secrets, as Windows' own clipboard history reads them.
#[cfg(all(windows, not(test)))]
fn is_secret() -> bool {
    use windows_sys::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    let marks = [
        "ExcludeClipboardContentFromMonitorProcessing",
        "CanIncludeInClipboardHistory",
        "Clipboard Viewer Ignore",
    ];
    marks.iter().any(|mark| {
        let mark: Vec<u16> = mark.encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated name alive for the call, and a question by its number.
        unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(mark.as_ptr())) != 0 }
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn every_key_offered_can_be_asked_for() {
        assert_eq!(codes("Alt+Shift+Space"), Some((1 | 4, 0x20)));
        assert_eq!(codes("Ctrl+Shift+F9"), Some((2 | 4, 0x78)));
        assert!(KEYS.iter().all(|k| codes(k).is_some()));
        assert_eq!(codes("Ctrl+A"), None);
        assert_eq!(codes(""), None);
    }

    /// Pressed, it says so with what was copied; a second one cannot have it, and once let
    /// go it is free. A key no keyboard here has, and no real press.
    #[test]
    fn a_key_is_heard_and_let_go() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY};
        const KEY: &str = "Ctrl+Alt+Shift+F23";
        let read = || Some(Clip::Text("복사한 글".into()));
        let (woke, waked) = std::sync::mpsc::channel();
        let wake = move || {
            let _ = woke.send(());
        };
        let first = listen(KEY, true, read, wake).expect("a thread");
        let press = |key: &Hotkey| {
            let id = key.thread.as_ref().unwrap().0;
            // SAFETY: a message to a thread of this test.
            unsafe { PostThreadMessageW(id, WM_HOTKEY, 1, 0) };
            key.rx.recv_timeout(Duration::from_secs(10)).expect("heard")
        };
        assert!(matches!(press(&first), Heard::Pressed(Some(Clip::Text(t))) if t == "복사한 글"));
        waked.recv_timeout(Duration::from_secs(10)).expect("woken");
        first.take_copied(false);
        assert!(matches!(press(&first), Heard::Pressed(None)));
        let second = listen(KEY, true, read, || ()).expect("a thread");
        let said = second.rx.recv_timeout(Duration::from_secs(10));
        assert!(matches!(said, Ok(Heard::Taken)));
        drop((first, second));
        let again = listen(KEY, true, read, || ()).expect("a thread");
        assert!(matches!(press(&again), Heard::Pressed(Some(_))));
    }
}
