//! A notification of Windows, for a person who is not looking at the app: a run ended, or a
//! node waits for them.
//!
//! It is the balloon of an icon beside the clock, which Windows shows as one of its own
//! notifications. The icon is there as long as the notification: the app keeps none.

#[cfg(all(windows, not(test)))]
pub(crate) use real::*;

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod real {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use eframe::egui;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NIN_BALLOONHIDE,
        NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IDI_APPLICATION, LoadIconW, SendMessageW, WM_APP, WM_GETICON,
        WM_LBUTTONUP,
    };

    /// What Windows sends the main window about the icon.
    const CALLBACK: u32 = WM_APP + 0x51;
    /// The icon goes after this at the latest: when notifications are off, nothing is ever
    /// heard of it.
    const LASTS: Duration = Duration::from_secs(60);

    static SHOWN: Mutex<Option<(isize, Instant)>> = Mutex::new(None);
    static CLICKED: AtomicBool = AtomicBool::new(false);
    static WAKE: OnceLock<egui::Context> = OnceLock::new();

    /// `text` in a field of `N` letters with its end mark, cut between characters.
    pub(super) fn field<const N: usize>(text: &str) -> [u16; N] {
        let mut out = [0; N];
        let mut at = 0;
        for c in text.chars() {
            if at + c.len_utf16() >= N {
                break;
            }
            at += c.encode_utf16(&mut out[at..]).len();
        }
        out
    }

    fn icon_of(window: isize) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window as HWND,
            uID: 1,
            ..Default::default()
        }
    }

    /// Shows `text` over the main window's name. False when Windows takes none.
    pub(crate) fn show(ctx: &egui::Context, window: Option<isize>, text: &str) -> bool {
        let Some(window) = window else {
            return false;
        };
        let _ = WAKE.set(ctx.clone());
        clear();
        let mut data = icon_of(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
        data.uCallbackMessage = CALLBACK;
        data.szTip = field("Symphony Canvas");
        data.szInfoTitle = field("Symphony Canvas");
        data.szInfo = field(text);
        data.dwInfoFlags = NIIF_USER;
        // SAFETY: questions to the app's own window, and a struct filled in above that is
        // alive for the call.
        unsafe {
            let own = [ICON_SMALL, ICON_BIG]
                .iter()
                .map(|size| SendMessageW(window as HWND, WM_GETICON, *size as usize, 0))
                .find(|icon| *icon != 0);
            data.hIcon = match own {
                Some(icon) => icon as _,
                None => LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
            };
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                return false;
            }
        }
        if let Ok(mut shown) = SHOWN.lock() {
            *shown = Some((window, Instant::now()));
        }
        true
    }

    /// Takes the icon away, and the notification with it.
    pub(crate) fn clear() {
        let shown = SHOWN.lock().ok().and_then(|mut shown| shown.take());
        if let Some((window, _)) = shown {
            // SAFETY: the icon by its window and number; one that is gone makes it fail.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &icon_of(window));
            }
        }
    }

    /// How long until the icon has to go (`None`: there is none). Past that it goes.
    pub(crate) fn tend() -> Option<Duration> {
        let since = SHOWN.lock().ok()?.as_ref()?.1;
        let left = LASTS.saturating_sub(since.elapsed());
        if left.is_zero() {
            clear();
            return None;
        }
        Some(left)
    }

    /// The person pressed it since the last time this was asked.
    pub(crate) fn clicked() -> bool {
        CLICKED.swap(false, Ordering::Relaxed)
    }

    /// Takes a message to the main window that is about the icon.
    pub(crate) fn heard(message: u32, l: LPARAM) -> bool {
        if message != CALLBACK {
            return false;
        }
        match l as u32 {
            NIN_BALLOONUSERCLICK | WM_LBUTTONUP => {
                CLICKED.store(true, Ordering::Relaxed);
                clear();
                if let Some(ctx) = WAKE.get() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }
            NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE => clear(),
            _ => {}
        }
        true
    }
}

/// A test hears what would have been shown, and nothing is.
#[cfg(any(test, not(windows)))]
mod pretend {
    use std::cell::{Cell, RefCell};

    use eframe::egui;

    thread_local! {
        static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static CLICKED: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn show(_: &egui::Context, _: Option<isize>, text: &str) -> bool {
        if cfg!(test) {
            TOLD.with_borrow_mut(|told| told.push(text.to_string()));
        }
        cfg!(test)
    }

    pub(crate) fn clear() {}

    pub(crate) fn tend() -> Option<std::time::Duration> {
        None
    }

    pub(crate) fn clicked() -> bool {
        CLICKED.replace(false)
    }

    #[cfg(windows)]
    pub(crate) fn heard(_: u32, _: isize) -> bool {
        false
    }

    #[cfg(test)]
    pub(crate) fn click() {
        CLICKED.set(true);
    }

    #[cfg(test)]
    pub(crate) fn told() -> Vec<String> {
        TOLD.take()
    }
}

#[cfg(any(test, not(windows)))]
pub(crate) use pretend::*;

#[cfg(all(test, windows))]
mod tests {
    use super::real;

    /// A long text is cut at a whole character and always ends.
    #[test]
    fn a_text_fits_its_field() {
        let read = |field: &[u16]| {
            let end = field.iter().position(|c| *c == 0).expect("an end");
            String::from_utf16(&field[..end]).expect("whole characters")
        };
        assert_eq!(read(&real::field::<8>("완료 3개")), "완료 3개");
        assert_eq!(read(&real::field::<4>("완료 3개")), "완료 ");
        assert_eq!(
            read(&real::field::<4>("ab🐝c")),
            "ab",
            "a pair is not parted"
        );
        assert_eq!(read(&real::field::<5>("ab🐝c")), "ab🐝");
    }
}
