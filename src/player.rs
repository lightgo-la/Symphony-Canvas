//! The part of the window a web video plays in.
//!
//! On Windows it is a WebView2 (the system's own browser part, which comes with Windows 11
//! and with Edge), a child window laid over the player's window at the place that window
//! leaves for it. It keeps nothing: every video is watched as in a private window. Elsewhere
//! a video opens in the person's browser.

use crate::webvideo::Show;

/// Whether videos play inside the app here.
pub(crate) const IN_APP: bool = cfg!(any(windows, test));

/// Where the video is drawn: left, top, width and height in the window's own pixels.
pub(crate) type Place = [i32; 4];

/// The one video that plays.
#[derive(Default)]
pub(crate) struct Player {
    #[cfg(all(windows, not(test)))]
    web: Option<web::Web>,
    #[cfg(test)]
    web: Option<told::Web>,
    /// Where it was put last, and whether it was to be seen.
    #[cfg(any(windows, test))]
    at: Option<(Place, bool)>,
    #[cfg(any(windows, test))]
    shown: Option<Show>,
}

#[cfg(any(windows, test))]
impl Player {
    /// Shows `what` at `place` of the window `parent`; hidden while something of the app is in
    /// front of it, as it would cover that. The error is why it cannot play here.
    pub(crate) fn put(
        &mut self,
        parent: isize,
        what: &Show,
        place: Place,
        seen: bool,
    ) -> Result<(), String> {
        if self.shown.as_ref() != Some(what) {
            self.close();
            // Not started unseen: a site may refuse to play then.
            if !seen {
                return Ok(());
            }
            self.web = Some(Maker::open(parent, what, place)?);
            self.shown = Some(what.clone());
            self.at = Some((place, true));
            return Ok(());
        }
        let (Some(web), Some((was, was_seen))) = (&self.web, self.at) else {
            return Ok(());
        };
        if was != place {
            web.move_to(place);
        }
        if was_seen != seen {
            web.show(seen);
        }
        self.at = Some((place, seen));
        Ok(())
    }

    /// The keyboard goes back to the app: a press on the app leaves it with the video.
    pub(crate) fn give_back_keys(&self) {
        if let Some(web) = &self.web {
            web.give_back_keys();
        }
    }
}

#[cfg(not(any(windows, test)))]
impl Player {
    pub(crate) fn put(&mut self, _: isize, _: &Show, _: Place, _: bool) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn give_back_keys(&self) {}
}

impl Player {
    pub(crate) fn is_open(&self) -> bool {
        #[cfg(any(windows, test))]
        return self.web.is_some();
        #[cfg(not(any(windows, test)))]
        false
    }

    /// The video ends.
    pub(crate) fn close(&mut self) {
        *self = Self::default();
    }
}

#[cfg(all(windows, not(test)))]
use web::Web as Maker;

#[cfg(test)]
use told::Web as Maker;

#[cfg(all(windows, not(test)))]
mod web {
    use std::borrow::Cow;

    use wry::{WebViewBuilderExtWindows as _, dpi};

    use super::Place;
    use crate::webvideo::Show;

    /// The app's own page is served under this name, which says to the video's site which app
    /// shows it.
    const NAME: &str = "symphonycanvas";

    pub(super) struct Web {
        view: wry::WebView,
        // The view uses it for as long as it lives.
        _context: wry::WebContext,
    }

    fn bounds([x, y, w, h]: Place) -> wry::Rect {
        wry::Rect {
            position: dpi::PhysicalPosition::new(x, y).into(),
            size: dpi::PhysicalSize::new(w.max(1), h.max(1)).into(),
        }
    }

    fn is_web(url: &str) -> bool {
        url.starts_with("https://") || url.starts_with("http://")
    }

    impl Web {
        pub(super) fn open(parent: isize, what: &Show, place: Place) -> Result<Self, String> {
            let parent = crate::filedialog::Parent::of(parent).ok_or("no window")?;
            let folder = crate::store::store_path()
                .and_then(|p| Some(p.parent()?.join("player")))
                .unwrap_or_else(|| std::env::temp_dir().join("symphony-canvas-player"));
            let mut context = wry::WebContext::new(Some(folder));
            let home = format!("https://{NAME}.localhost/");
            let own_page = matches!(what, Show::Page(_));
            let start = home.clone();
            let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
                .with_bounds(bounds(place))
                .with_autoplay(true)
                .with_focused(false)
                .with_incognito(true)
                .with_devtools(false)
                .with_background_color((0, 0, 0, 255))
                // A page asks for the camera, the place or notices: a video needs none.
                .with_permission_handler(|_| wry::PermissionResponse::Deny)
                .with_download_started_handler(|_, _| false)
                // What the video links to opens in the person's browser.
                .with_new_window_req_handler(|url, _| {
                    if is_web(&url) {
                        crate::gui::open_external(url);
                    }
                    wry::NewWindowResponse::Deny
                })
                // The app's page stays; another one may lead on, but only through the web.
                .with_navigation_handler(move |url| {
                    if own_page {
                        url.starts_with(&start)
                    } else {
                        is_web(&url)
                    }
                });
            let builder = match what {
                Show::Page(html) => {
                    let html = html.clone();
                    builder
                        .with_custom_protocol(NAME.into(), move |_, _| {
                            let body = Cow::Owned(html.clone().into_bytes());
                            wry::http::Response::builder()
                                .header("Content-Type", "text/html; charset=utf-8")
                                .header("Referrer-Policy", "strict-origin-when-cross-origin")
                                .body(body)
                                .unwrap_or_default()
                        })
                        .with_https_scheme(true)
                        .with_url(home)
                }
                Show::Site(url) => builder.with_url(url),
            };
            let view = builder.build_as_child(&parent).map_err(|e| e.to_string())?;
            Ok(Self {
                view,
                _context: context,
            })
        }

        pub(super) fn move_to(&self, place: Place) {
            let _ = self.view.set_bounds(bounds(place));
        }

        pub(super) fn show(&self, seen: bool) {
            let _ = self.view.set_visible(seen);
        }

        pub(super) fn give_back_keys(&self) {
            let _ = self.view.focus_parent();
        }
    }
}

/// Tests open no browser: what would have been done is written down.
#[cfg(test)]
pub(crate) mod told {
    use super::Place;
    use crate::webvideo::Show;

    thread_local! {
        static DONE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        /// Why the next one does not open.
        pub(crate) static FAILS: std::cell::RefCell<Option<String>> =
            const { std::cell::RefCell::new(None) };
    }

    /// What was done since the last call.
    pub(crate) fn done() -> Vec<String> {
        DONE.with_borrow_mut(std::mem::take)
    }

    fn write(what: String) {
        // Thread locals may be gone when the last player is.
        let _ = DONE.try_with(|d| d.borrow_mut().push(what));
    }

    pub(super) struct Web;

    impl Web {
        pub(super) fn open(_: isize, what: &Show, place: Place) -> Result<Self, String> {
            if let Some(why) = FAILS.with_borrow_mut(Option::take) {
                return Err(why);
            }
            let kind = match what {
                Show::Page(_) => "page",
                Show::Site(_) => "site",
            };
            write(format!("open {kind} {}x{}", place[2], place[3]));
            Ok(Self)
        }

        pub(super) fn move_to(&self, place: Place) {
            write(format!("move {}x{}", place[2], place[3]));
        }

        pub(super) fn show(&self, seen: bool) {
            write(if seen { "show" } else { "hide" }.to_string());
        }

        pub(super) fn give_back_keys(&self) {
            write("keys back".to_string());
        }
    }

    impl Drop for Web {
        fn drop(&mut self) {
            write("close".to_string());
        }
    }
}
