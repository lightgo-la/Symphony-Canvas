//! Whether a newer version was released. GitHub is asked when the person asks (the About
//! window), or once a day when they switched that on: until then the app asks nobody. All
//! that goes out is a request for the public page of the newest release.

use std::io::Read as _;
use std::sync::mpsc;
use std::time::Duration;

use crate::i18n::t;
use crate::state::App;

/// How often the app looks by itself, when it may.
const EVERY: u64 = 24 * 3600;
/// How soon it asks again when nobody answered (no network yet as the PC starts).
const AGAIN: u64 = 3600;
const LIMIT: Duration = Duration::from_secs(15);

/// A released version and its page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub(crate) version: String,
    pub(crate) page: String,
    /// What this PC can take in by itself (see `selfupdate`).
    pub(crate) package: Option<crate::selfupdate::Package>,
}

/// What is known of the newest release.
#[derive(Default)]
pub(crate) enum Look {
    #[default]
    NotAsked,
    Asking(mpsc::Receiver<Result<Release, String>>),
    /// This is the newest.
    Newest,
    Newer(Release),
    Failed(String),
}

/// `v1.2.3` as numbers; None for a tag that is no version.
fn numbers(tag: &str) -> Option<[u64; 3]> {
    let tag = tag.trim().trim_start_matches(['v', 'V']);
    let plain = tag.split(['-', '+']).next()?;
    let mut out = [0; 3];
    let mut parts = plain.split('.');
    for n in &mut out {
        *n = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Asks `url` (GitHub's "latest release", which is never a draft or a trial version).
pub(crate) fn ask(url: &str, limit: Duration) -> Result<Release, String> {
    let response = crate::http::api_client(limit)?
        .get(url)
        // GitHub refuses a request without one. It names the app, not the person.
        .header("User-Agent", "SymphonyCanvas")
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "GitHub에 연결하지 못했습니다. 인터넷 연결을 확인하세요.".to_string())?;
    match response.status().as_u16() {
        200 => {}
        403 | 429 => {
            return Err("GitHub가 지금은 답하지 않습니다. 조금 뒤에 다시 확인하세요.".into());
        }
        _ => return Err("GitHub에서 판 정보를 읽지 못했습니다.".into()),
    }
    let mut body = Vec::new();
    let read = response.take(1 << 20).read_to_end(&mut body);
    let told: Option<serde_json::Value> =
        read.ok().and_then(|_| serde_json::from_slice(&body).ok());
    let tag = told.as_ref().and_then(|v| v["tag_name"].as_str());
    let Some(version) = tag.filter(|t| numbers(t).is_some()) else {
        return Err("GitHub에서 판 정보를 읽지 못했습니다.".into());
    };
    // Opened in the browser: a page of this project, whatever the answer says.
    let ours = format!("{}/releases/", crate::panels::REPOSITORY);
    let page = told
        .as_ref()
        .and_then(|v| v["html_url"].as_str())
        .filter(|p| p.starts_with(&ours))
        .map_or_else(|| format!("{ours}latest"), str::to_string);
    Ok(Release {
        version: version.trim_start_matches(['v', 'V']).to_string(),
        page,
        package: told.as_ref().and_then(crate::selfupdate::package),
    })
}

impl App {
    /// Where the newest release is asked for. A test asks nobody but the server it started.
    fn newest_release_url(&self) -> String {
        #[cfg(test)]
        {
            let none = "http://127.0.0.1:9/".to_string();
            self.newer_from.clone().unwrap_or(none)
        }
        #[cfg(not(test))]
        {
            let project = crate::panels::REPOSITORY.trim_start_matches("https://github.com/");
            format!("https://api.github.com/repos/{project}/releases/latest")
        }
    }

    pub(crate) fn look_for_newer(&mut self) {
        if matches!(self.newer, Look::Asking(_)) {
            return;
        }
        let url = self.newest_release_url();
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("newest-release".into())
            .spawn(move || {
                let _ = tx.send(ask(&url, LIMIT));
            });
        self.newer = match started {
            Ok(_) => Look::Asking(rx),
            Err(e) => Look::Failed(e.to_string()),
        };
    }

    /// Takes the answer, and looks by itself once a day when it may.
    pub(crate) fn poll_newer(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if self.config.look_for_new {
            let now = crate::state::unix_now();
            let left = EVERY.saturating_sub(now.saturating_sub(self.config.looked_for_new));
            if left == 0 {
                self.config.looked_for_new = now;
                self.mark_dirty();
                self.look_for_newer();
            } else {
                // The app may stay open for days with nothing else to wake it.
                ctx.request_repaint_after(Duration::from_secs(left + 1));
            }
        }
        let Look::Asking(rx) = &self.newer else {
            return;
        };
        let answer = rx.try_recv();
        // Counted as the day's look, one with no network was the last until tomorrow.
        if self.config.look_for_new
            && matches!(answer, Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected))
        {
            self.config.looked_for_new = crate::state::unix_now().saturating_sub(EVERY - AGAIN);
            self.dirty = true;
        }
        // What an earlier look failed to take in is tried again.
        if matches!(self.update, crate::selfupdate::Update::Failed(_)) {
            self.update = Default::default();
        }
        self.newer = match answer {
            Ok(Ok(found)) => {
                if numbers(&found.version) > numbers(env!("CARGO_PKG_VERSION")) {
                    // Also for the look the app took by itself, with no window open.
                    self.status = t(lang, "새 판이 나왔습니다: {v} · 설정 → 정보에서 받기")
                        .replace("{v}", &found.version);
                    Look::Newer(found)
                } else {
                    Look::Newest
                }
            }
            Ok(Err(why)) => Look::Failed(why),
            Err(mpsc::TryRecvError::Disconnected) => {
                Look::Failed("GitHub에서 판 정보를 읽지 못했습니다.".into())
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
        };
    }

    /// The About window's part: what is known, and a press that asks or opens the page.
    pub(crate) fn newer_row(&mut self, ui: &mut egui::Ui, pal: &crate::theme::Palette) {
        let lang = self.config.lang;
        let own = env!("CARGO_PKG_VERSION");
        let look = t(lang, "새 판 확인").to_string();
        let (title, detail, new) = match &self.newer {
            Look::NotAsked => (
                look,
                t(lang, "누를 때만 GitHub에 최신 판 번호를 물어봅니다").to_string(),
                false,
            ),
            Look::Asking(_) => (look, t(lang, "확인하는 중…").to_string(), false),
            Look::Newest => (
                look,
                t(lang, "최신 판을 쓰고 있습니다 ({v})").replace("{v}", own),
                false,
            ),
            Look::Newer(r) => (
                t(lang, "새 판 {v} 받기").replace("{v}", &r.version),
                t(
                    lang,
                    "받는 곳을 브라우저로 엽니다. 저장한 캔버스와 설정은 그대로 남습니다.",
                )
                .to_string(),
                true,
            ),
            Look::Failed(why) => (look, crate::i18n::translated(lang, why).to_string(), false),
        };
        // Where the app can change itself, the row does that instead.
        let own_way = self.update_words();
        let by_itself = own_way.is_some();
        let (title, detail, new) = own_way.unwrap_or((title, detail, new));
        let icon = if new {
            crate::gui::Icon::Sparkle
        } else {
            crate::gui::Icon::Bell
        };
        if crate::gui::action_row(ui, pal, icon, &title, &detail, new).clicked() {
            if by_itself {
                self.press_update(ui.ctx());
            } else if let Look::Newer(r) = &self.newer {
                if !crate::gui::open_external(&r.page) {
                    self.status = t(lang, "브라우저를 열지 못했습니다.").to_string();
                }
            } else {
                self.look_for_newer();
            }
        }
        if ui
            .checkbox(
                &mut self.config.look_for_new,
                t(lang, "하루에 한 번 스스로 확인"),
            )
            .on_hover_text(t(
                lang,
                "앱이 켜져 있을 때 하루에 한 번 GitHub에 최신 판 번호를 물어보고, 새 판이 있으면 아래 상태 줄에 알립니다. 이 PC의 정보는 보내지 않습니다.",
            ))
            .changed()
        {
            self.config.auto_update &= self.config.look_for_new;
            self.mark_dirty();
        }
        self.auto_update_row(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::headless_app;

    #[test]
    fn versions_are_compared_by_number() {
        assert_eq!(numbers("v0.10.2"), Some([0, 10, 2]));
        assert!(numbers("v0.10.0") > numbers("0.9.9"));
        assert_eq!(numbers("1.2.3-rc.1"), Some([1, 2, 3]));
        for no in ["", "v1", "1.2", "1.2.3.4", "latest", "v1.x.3", "nightly-1"] {
            assert_eq!(numbers(no), None, "{no}");
        }
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some(), "this one's");
    }

    /// Answers one request with `status` and `body`; gives back what was asked.
    fn server(status: &str, body: &str) -> (String, mpsc::Receiver<String>) {
        use std::io::{BufRead as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = String::new();
            let mut lines = std::io::BufReader::new(stream.try_clone().unwrap());
            while lines.read_line(&mut head).unwrap_or(0) > 2 {}
            let _ = stream.write_all(answer.as_bytes());
            let _ = tx.send(head);
        });
        (url, rx)
    }

    fn told(status: &str, body: &str) -> Result<Release, String> {
        ask(&server(status, body).0, Duration::from_secs(5))
    }

    #[test]
    fn a_release_is_read_and_its_page_is_ours() {
        let ours = format!("{}/releases/tag/v9.1.0", crate::panels::REPOSITORY);
        let got = told(
            "200 OK",
            &format!(r#"{{"tag_name":"v9.1.0","html_url":"{ours}"}}"#),
        );
        let want = Release {
            version: "9.1.0".into(),
            page: ours,
            package: None,
        };
        assert_eq!(got, Ok(want));
        // A page that is not this project's is not opened.
        for page in [
            r#""https://example.com/a.exe""#,
            r#""https://github.com/lightgo-la/Symphony-Canvas.evil/releases/""#,
            "null",
        ] {
            let got = told(
                "200 OK",
                &format!(r#"{{"tag_name":"v9.1.0","html_url":{page}}}"#),
            );
            let page = format!("{}/releases/latest", crate::panels::REPOSITORY);
            assert_eq!(got.unwrap().page, page);
        }
        for (status, body) in [
            ("200 OK", "not json"),
            ("200 OK", r#"{"tag_name":"nightly"}"#),
            ("200 OK", "{}"),
            ("404 Not Found", "{}"),
            ("403 Forbidden", "{}"),
        ] {
            assert!(told(status, body).is_err(), "{status} {body}");
        }
    }

    fn after(app: &mut App, ctx: &egui::Context) {
        for _ in 0..500 {
            app.poll_newer(ctx);
            if !matches!(app.newer, Look::Asking(_)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer");
    }

    #[test]
    fn only_a_newer_version_is_told() {
        let ctx = egui::Context::default();
        for (tag, newer) in [
            ("v99.0.0", true),
            (env!("CARGO_PKG_VERSION"), false),
            ("v0.0.1", false),
        ] {
            let (mut app, _frame) = headless_app(&ctx);
            let status = app.status.clone();
            let (url, asked) = server("200 OK", &format!(r#"{{"tag_name":"{tag}"}}"#));
            app.newer_from = Some(url);
            app.look_for_newer();
            after(&mut app, &ctx);
            assert_eq!(matches!(app.newer, Look::Newer(_)), newer, "{tag}");
            assert_eq!(app.status != status, newer, "{tag}: {}", app.status);
            let head = asked.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(head.starts_with("GET /latest"), "{head}");
            let agent = head
                .lines()
                .find(|l| l.to_lowercase().starts_with("user-agent"));
            assert_eq!(agent.unwrap().split(": ").nth(1), Some("SymphonyCanvas"));
        }
    }

    /// Nobody is asked until the person switched it on, and then once a day.
    #[test]
    fn it_looks_by_itself_only_when_it_may() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        assert!(!app.config.look_for_new, "off to begin with");
        app.poll_newer(&ctx);
        assert!(matches!(app.newer, Look::NotAsked));
        app.config.look_for_new = true;
        let (url, _asked) = server("200 OK", r#"{"tag_name":"v99.0.0"}"#);
        app.newer_from = Some(url);
        app.poll_newer(&ctx);
        after(&mut app, &ctx);
        assert!(matches!(app.newer, Look::Newer(_)));
        // Not again the same day; the next day it is due.
        app.newer = Look::NotAsked;
        app.poll_newer(&ctx);
        assert!(matches!(app.newer, Look::NotAsked), "asked twice in a day");
        app.config.looked_for_new -= EVERY;
        app.poll_newer(&ctx);
        assert!(
            !matches!(app.newer, Look::NotAsked),
            "not asked the next day"
        );
        // Nobody answered: asked again in an hour, not tomorrow, and not at once.
        after(&mut app, &ctx);
        app.newer = Look::NotAsked;
        app.config.looked_for_new = 0;
        app.newer_from = Some(server("503 Service Unavailable", "").0);
        app.poll_newer(&ctx);
        after(&mut app, &ctx);
        assert!(matches!(app.newer, Look::Failed(_)));
        app.poll_newer(&ctx);
        assert!(matches!(app.newer, Look::Failed(_)), "asked again at once");
        app.config.looked_for_new -= AGAIN;
        app.poll_newer(&ctx);
        assert!(
            matches!(app.newer, Look::Asking(_)),
            "not asked an hour later"
        );
    }
}
