//! Videos of the web on the canvas: what a link leads to, what its site says about it, and
//! what of it goes to the model.
//!
//! Only Gemini takes a video. It watches a public YouTube video by its address, and any
//! other one as a file: that is fetched here and handed over. Another AI is shown a file's
//! scenes as pictures and told what is said in it, or reads what Gemini writes of a video it
//! watched, or the transcript the person pasted (`videowatch`). YouTube videos are never
//! fetched, nor their subtitles (its terms allow neither). For a page whose video cannot be
//! had, the page's own words are what there is, and the answer says so.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use reqwest::Url;

use crate::i18n::{Lang, t};
use crate::llm::{ContextBlock, LlmRequest, VideoFrom, VideoInput};
use crate::node::{NodeMode, PromptNode};
use crate::run::{JobError, JobResult};
use crate::store::Provider;
use crate::videowatch::{Eyes, Help, Paid};

/// The largest video file fetched for the model.
const MAX_FILE: u64 = 500 * 1024 * 1024;
/// The largest one that goes in the request itself (a request may be 20 MB, and base64 makes
/// a third more of it); a larger one is uploaded first.
const INLINE: u64 = 14 * 1024 * 1024;
/// A video's picture is not larger than this.
const MAX_PICTURE: u64 = 8 * 1024 * 1024;
/// What a site says about a video.
const MAX_ABOUT: u64 = 1024 * 1024;
/// How long a site may take to tell about a video.
const ANSWER_TIME: Duration = Duration::from_secs(20);
/// Characters of a page's text that go along with a video, or in its place.
const PAGE_CHARS: usize = 12_000;
/// A page with fewer characters than this says too little to answer from.
const LEAST_TEXT: usize = 200;
/// Tokens a second of video comes to: a picture of it and its sound.
const TOKENS_A_SECOND: u64 = 100;
/// How long a video is taken to be when nobody says.
const USUAL_SECONDS: u64 = 600;
/// The least time a video node gets: the model watches it all before its first word.
pub(crate) const LEAST_TIME: Duration = Duration::from_secs(600);

/// The video of a node: its link, and what its site said about it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WebVideo {
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u32>,
    /// The part that is looked at, in seconds. None: from the start, to the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<u32>,
    /// The video found in a page: a file's address, or a YouTube one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub inside: String,
    /// What is said in it, pasted by the person: any AI can answer from it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub script: String,
    /// The day its site told this (days since 1970): it is not kept longer than the site
    /// allows (`KEPT_DAYS`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub told_on: Option<u32>,
}

/// What YouTube says of a video may be kept for 30 days, then it is asked anew or deleted
/// (its developer policies, III.E.4). The others are treated alike.
pub(crate) const KEPT_DAYS: u32 = 29;

impl WebVideo {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Another link: what was said about the last one goes.
    pub fn forget(&mut self) {
        *self = Self {
            url: std::mem::take(&mut self.url),
            ..Self::default()
        };
    }

    /// What its site told goes; the link, the part and the transcript are the person's.
    pub(crate) fn forget_told(&mut self) {
        (self.title, self.author) = Default::default();
        (self.seconds, self.told_on) = (None, None);
    }

    /// The part looked at, when it is one: an end before its start is no part.
    pub fn part(&self) -> (Option<u32>, Option<u32>) {
        let start = self.start.filter(|s| *s > 0);
        let end = self.end.filter(|e| *e > start.unwrap_or(0));
        (start, end)
    }

    /// How long the part looked at is, as far as it is known.
    pub(crate) fn known_seconds(&self) -> Option<u64> {
        let (start, end) = self.part();
        let end = match (end, self.seconds) {
            (Some(end), Some(all)) => end.min(all),
            (end, all) => end.or(all)?,
        };
        Some(u64::from(end.saturating_sub(start.unwrap_or(0))))
    }

    /// `known_seconds`, or what a video usually takes.
    pub(crate) fn likely_seconds(&self) -> u64 {
        self.known_seconds().unwrap_or(USUAL_SECONDS)
    }

    /// Tokens an AI that watches it reads.
    pub(crate) fn tokens(&self) -> u64 {
        self.likely_seconds() * TOKENS_A_SECOND
    }
}

/// What a link leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    YouTube(String),
    /// Its number, and the key of an unlisted one.
    Vimeo(String, Option<String>),
    Dailymotion(String),
    Ted(String),
    /// A video file.
    File,
    /// Any other page.
    Page,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub site: Site,
    pub url: Url,
    /// Where it asks to start (`t=90`).
    pub at: Option<u32>,
}

/// Endings of the files that are videos, with the type the model is told.
const FILES: [(&str, &str); 10] = [
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("webm", "video/webm"),
    ("mov", "video/quicktime"),
    ("mpeg", "video/mpeg"),
    ("mpg", "video/mpg"),
    ("avi", "video/avi"),
    ("wmv", "video/wmv"),
    ("flv", "video/x-flv"),
    ("3gp", "video/3gpp"),
];

fn file_type(url: &Url) -> Option<&'static str> {
    let ext = url.path().rsplit_once('.')?.1.to_ascii_lowercase();
    FILES.iter().find(|(e, _)| *e == ext).map(|(_, t)| *t)
}

fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    ["www.", "m.", "music."]
        .iter()
        .find_map(|p| host.strip_prefix(p))
        .map(str::to_string)
        .unwrap_or(host)
}

fn is_youtube_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// A name in an address that is safe in another one.
fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The number of the video in the steps of a Vimeo address, and what comes after it. A
/// showcase, a group or an event has a number of its own, which is no video's: a video in it
/// is named after that (12-27, B10).
fn vimeo(steps: &[&str]) -> Option<usize> {
    let number = |i: &usize| steps.get(*i).is_some_and(|s| is_number(s));
    let named = steps.iter().position(|s| matches!(*s, "video" | "videos"));
    named.map(|i| i + 1).filter(number).or_else(|| {
        let many = matches!(steps.first()?, &("showcase" | "album" | "groups" | "event"));
        (!many).then(|| steps.iter().position(|s| is_number(s)))?
    })
}

/// What `text` leads to when it is one web address and nothing else.
pub fn link(text: &str) -> Option<Link> {
    let text = text.trim();
    if text.is_empty() || text.len() > 4096 || text.contains(char::is_whitespace) {
        return None;
    }
    let bare = |site: &str| text.starts_with(site);
    let url = if text.contains("://") {
        Url::parse(text).ok()?
    } else if ["youtu.be/", "youtube.com/", "www.", "m.youtube.com/"]
        .iter()
        .chain(&["vimeo.com/", "dai.ly/"])
        .any(|s| bare(s))
    {
        Url::parse(&format!("https://{text}")).ok()?
    } else {
        return None;
    };
    // A name and password in it would go to every site it is sent to.
    let plain = url.username().is_empty() && url.password().is_none();
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() || !plain {
        return None;
    }
    let query = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    let steps: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    let host = host_of(&url);
    let youtube = |id: Option<String>| id.filter(|id| is_youtube_id(id)).map(Site::YouTube);
    let site = match host.as_str() {
        "youtube.com" | "youtube-nocookie.com" => match steps.as_slice() {
            ["watch", ..] => youtube(query("v")),
            ["shorts" | "live" | "embed" | "v", id, ..] => youtube(Some(id.to_string())),
            _ => None,
        },
        "youtu.be" => youtube(steps.first().map(|id| id.to_string())),
        "vimeo.com" | "player.vimeo.com" => vimeo(&steps).map(|i| {
            let key = steps.get(i + 1).map(|k| k.to_string());
            let key = query("h").or(key).filter(|k| is_slug(k));
            Site::Vimeo(steps[i].to_string(), key)
        }),
        "dailymotion.com" | "geo.dailymotion.com" => match steps.as_slice() {
            ["video", id, ..] => Some(id.to_string()),
            _ => query("video"),
        }
        .filter(|id| is_slug(id))
        .map(Site::Dailymotion),
        "dai.ly" => steps
            .first()
            .filter(|id| is_slug(id))
            .map(|id| Site::Dailymotion(id.to_string())),
        "ted.com" => match steps.as_slice() {
            ["talks", talk, ..] if is_slug(talk) => Some(Site::Ted(talk.to_string())),
            _ => None,
        },
        _ => None,
    };
    let site = site.unwrap_or(if file_type(&url).is_some() {
        Site::File
    } else {
        Site::Page
    });
    // Vimeo's shared links and files have it after a `#`, a file with its end: `#t=10,20`.
    let mark = || {
        let at = url.fragment()?.strip_prefix("t=")?;
        at.split(',').next().map(str::to_string)
    };
    // Each site has a name of its own for it. In the address of a file or a page `t` and
    // `start` are something else: a time stamp, the number of a list's first line (B11).
    let at = match &site {
        Site::YouTube(_) => query("t").or_else(|| query("start")).or_else(mark),
        Site::Vimeo(..) => query("t").or_else(mark),
        Site::Dailymotion(_) => query("start"),
        Site::Ted(_) => query("t"),
        Site::File => mark(),
        Site::Page => None,
    };
    let at = at.and_then(|t| clock(&t)).filter(|s| *s > 0);
    Some(Link { site, url, at })
}

/// What the terms of a site leave to an app that its keepers did not license.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terms {
    /// No rule of its own beyond what every site has.
    Usual,
    /// Dailymotion (terms of use 2.6, 6.1): no program reads its pages, names and pictures.
    /// A person may open one.
    NotRead,
    /// TED (terms of use 6.4): nothing of it goes into an AI, not for research either. It may
    /// be played in TED's own player.
    NoAi,
}

impl Link {
    pub fn terms(&self) -> Terms {
        let host = host_of(&self.url);
        let of = |site: &str| {
            host.strip_suffix(site)
                .is_some_and(|h| h.is_empty() || h.ends_with('.'))
        };
        if of("ted.com") {
            Terms::NoAi
        } else if of("dailymotion.com") || of("dai.ly") {
            Terms::NotRead
        } else {
            Terms::Usual
        }
    }

    /// Whether its site tells about it, and what it told is to be asked anew one day.
    pub(crate) fn told_by_site(&self) -> bool {
        self.about_url().is_some()
    }

    /// Whether both lead to one video, however each is written.
    pub(crate) fn same_video(&self, other: &Link) -> bool {
        let bare = |l: &Link| {
            let mut url = l.url.clone();
            url.set_fragment(None);
            url
        };
        match (&self.site, &other.site) {
            (Site::Vimeo(a, _), Site::Vimeo(b, _)) => a == b,
            (Site::File, Site::File) | (Site::Page, Site::Page) => bare(self) == bare(other),
            (a, b) => a == b,
        }
    }

    /// Known to be a video from its address alone.
    pub fn is_video(&self) -> bool {
        self.site != Site::Page
    }

    /// The address a person opens in a browser, and the model is told.
    pub fn address(&self) -> String {
        match &self.site {
            Site::YouTube(id) => format!("https://www.youtube.com/watch?v={id}"),
            _ => self.url.to_string(),
        }
    }

    /// The name of its site.
    pub fn site_name(&self) -> String {
        match &self.site {
            Site::YouTube(_) => "YouTube".into(),
            Site::Vimeo(..) => "Vimeo".into(),
            Site::Dailymotion(_) => "Dailymotion".into(),
            Site::Ted(_) => "TED".into(),
            Site::File | Site::Page => host_of(&self.url),
        }
    }

    /// Where its site tells about it as JSON (oEmbed).
    fn about_url(&self) -> Option<Url> {
        let base = match &self.site {
            Site::YouTube(_) => "https://www.youtube.com/oembed",
            Site::Vimeo(..) => "https://vimeo.com/api/oembed.json",
            Site::Ted(_) => "https://www.ted.com/services/v1/oembed.json",
            Site::Dailymotion(_) | Site::File | Site::Page => return None,
        };
        let mut url = Url::parse(base).ok()?;
        url.query_pairs_mut()
            .append_pair("url", &self.address())
            .append_pair("format", "json")
            .append_pair("width", "1280");
        Some(url)
    }
}

/// The link in `text`: a line of its own first, then any word that is a video's address.
fn link_in(text: &str) -> Option<String> {
    let alone = text.lines().map(str::trim).find(|l| link(l).is_some());
    alone
        .or_else(|| {
            text.split_whitespace()
                .find(|w| link(w).is_some_and(|l| l.is_video()))
        })
        .map(str::to_string)
}

/// The link of a node: the one in its box, else the one its prompt names (a plan writes it
/// there).
pub fn link_of(node: &PromptNode) -> Option<Link> {
    link(&node.video.url).or_else(|| link(&link_in(&node.prompt)?))
}

/// A link that stands in the prompt on a line of its own moves to its box.
pub fn settle(node: &mut PromptNode) {
    if node.mode != NodeMode::WebVideo || !node.video.url.trim().is_empty() {
        return;
    }
    let Some(found) = link_in(&node.prompt) else {
        return;
    };
    let rest: Vec<&str> = node.prompt.lines().filter(|l| l.trim() != found).collect();
    node.prompt = rest.join("\n").trim().to_string();
    let at = link(&found).and_then(|l| l.at);
    node.video = WebVideo {
        url: found,
        start: at,
        ..WebVideo::default()
    };
}

/// Seconds from what a person writes: `90`, `1:30`, `1:02:03`, `1h2m3s`, `2분 30초`.
pub fn clock(text: &str) -> Option<u32> {
    let text: String = text
        .replace("시간", "h")
        .replace('분', "m")
        .replace('초', "s")
        .to_ascii_lowercase()
        .split_whitespace()
        .collect();
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        if parts.len() > 3 {
            return None;
        }
        return parts.iter().try_fold(0u32, |sum, p| {
            let n: u32 = p.parse().ok()?;
            sum.checked_mul(60)?.checked_add(n)
        });
    }
    let (mut sum, mut n) = (0u32, String::new());
    for c in text.chars() {
        if c.is_ascii_digit() {
            n.push(c);
            continue;
        }
        let each = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        let part: u32 = n.parse().ok()?;
        sum = sum.checked_add(part.checked_mul(each)?)?;
        n.clear();
    }
    if !n.is_empty() {
        sum = sum.checked_add(n.parse().ok()?)?;
    }
    (!text.is_empty()).then_some(sum)
}

/// `1:02:03`, or `2:05` under an hour.
pub fn clock_text(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// ── Showing ────────────────────────────────────────────────────────

/// What the player's window loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Show {
    /// A page of this app with the site's own player in it. YouTube refuses one that does
    /// not come from a page with an address (error 153).
    Page(String),
    /// The page itself.
    Site(String),
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What the terms leave of a video: those of its link's site, and of the site it was found
/// at (12-27, B3).
fn terms_of(link: &Link, found: Option<&Link>) -> Terms {
    match link.terms() {
        Terms::Usual => found.map_or(Terms::Usual, Link::terms),
        own => own,
    }
}

/// The video that is shown: the link's own, or the one found in its page.
fn shown(video: &WebVideo) -> Option<Link> {
    let page = link(&video.url)?;
    Some(match page.site {
        Site::Page => link(&video.inside).unwrap_or(page),
        _ => page,
    })
}

/// Whether YouTube's player shows `video`: its terms are agreed to first.
pub(crate) fn plays_youtube(video: &WebVideo) -> bool {
    shown(video).is_some_and(|l| matches!(l.site, Site::YouTube(_)))
}

/// How `video` is shown. None: in the person's browser.
pub fn show(video: &WebVideo) -> Option<Show> {
    let link = shown(video)?;
    let (start, end) = video.part();
    // The link's own start was put in the box: emptied, it plays from the start (C6). One
    // in a page starts where the page starts it.
    let own = matches!(self::link(&video.url), Some(l) if l.site != Site::Page);
    let start = start.or(link.at.filter(|_| !own));
    let after = |mark: &str| start.map(|s| format!("{mark}{s}")).unwrap_or_default();
    let player = match &link.site {
        Site::YouTube(id) => {
            let end = end.map(|e| format!("&end={e}")).unwrap_or_default();
            // YouTube's player that does not follow who watches.
            format!(
                "https://www.youtube-nocookie.com/embed/{id}?autoplay=1&rel=0{}{end}",
                after("&start=")
            )
        }
        Site::Vimeo(id, key) => {
            let key = key.as_ref().map(|k| format!("&h={k}")).unwrap_or_default();
            format!(
                "https://player.vimeo.com/video/{id}?autoplay=1&dnt=1{key}{}",
                after("#t=")
            )
        }
        // Its player answers only to sites it knows (403), and its terms (6.9) leave no room
        // for its page inside another program.
        Site::Dailymotion(_) => return None,
        Site::Ted(talk) => format!("https://embed.ted.com/talks/{talk}"),
        Site::File => {
            let mut url = link.url.clone();
            url.set_fragment(
                match (start, end) {
                    (None, None) => None,
                    (s, None) => Some(format!("t={}", s.unwrap_or(0))),
                    (s, Some(e)) => Some(format!("t={},{e}", s.unwrap_or(0))),
                }
                .as_deref(),
            );
            let src = escaped(url.as_str());
            // A page of `https` plays nothing of `http`.
            if url.scheme() == "http" {
                return Some(Show::Site(url.to_string()));
            }
            return Some(Show::Page(shell(&format!(
                "<video src=\"{src}\" controls autoplay playsinline></video>"
            ))));
        }
        Site::Page => return Some(Show::Site(link.url.to_string())),
    };
    let src = escaped(&player);
    Some(Show::Page(shell(&format!(
        "<iframe src=\"{src}\" allow=\"autoplay; encrypted-media; fullscreen; picture-in-picture\" \
         referrerpolicy=\"strict-origin-when-cross-origin\" allowfullscreen></iframe>"
    ))))
}

fn shell(body: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><style>html,body{{margin:0;height:100%;\
         background:#000;overflow:hidden}}iframe,video{{border:0;width:100%;height:100%;\
         display:block}}</style>{body}"
    )
}

// ── What its site says about it ────────────────────────────────────

#[cfg(test)]
thread_local! {
    /// The server that stands for the sites of the web, for the jobs this thread starts.
    pub(crate) static STAND_IN: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// How sites are asked.
#[derive(Clone, Debug, Default)]
pub struct Asking {
    /// Addresses of this network too (the web setting).
    pub private: bool,
    /// Tests: a server that stands for the sites.
    #[cfg(test)]
    pub stand_in: Option<String>,
}

impl Asking {
    pub(crate) fn of(cfg: &crate::store::AppConfig) -> Self {
        Self {
            private: cfg.crawl_allow_private,
            #[cfg(test)]
            stand_in: STAND_IN.with_borrow(Clone::clone),
        }
    }

    fn about(&self, link: &Link) -> Option<Url> {
        let url = link.about_url()?;
        #[cfg(test)]
        if let Some(base) = &self.stand_in {
            let mut to = Url::parse(base).ok()?;
            to.set_path(&format!("/{}/oembed", link.site_name()));
            to.set_query(url.query());
            return Some(to);
        }
        Some(url)
    }
}

/// What is known about a video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub seconds: Option<u32>,
    pub about: String,
    /// The address of its picture.
    pub picture: String,
    /// The video in a page (`WebVideo::inside`).
    pub inside: String,
    /// The page's own words.
    pub text: String,
}

/// Asks the video's site about it. The error is for the person.
pub fn look_up(link: &Link, asking: &Asking) -> Result<Info, String> {
    // A page this one leads to is asked for what its site allows (`from_page`).
    if link.terms() == Terms::NotRead {
        return Ok(Info::default());
    }
    // Tests ask no site of the real web.
    #[cfg(test)]
    if !asking.private || (asking.stand_in.is_none() && link.about_url().is_some()) {
        return Err("not asked in a test".into());
    }
    let timeout = ANSWER_TIME;
    if let Some(about) = asking.about(link) {
        let (body, _) = crate::web::small_file(&about, MAX_ABOUT, timeout, asking.private)
            .map_err(|e| {
                let gone = ["HTTP 400", "HTTP 401", "HTTP 403", "HTTP 404"];
                if gone.iter().any(|g| e.starts_with(g)) {
                    format!("{GONE} ({e})")
                } else {
                    e
                }
            })?;
        return serde_json::from_slice(&body)
            .map(|v| from_oembed(&v))
            .map_err(|e| e.to_string());
    }
    if link.site == Site::File {
        let name = link.url.path_segments().and_then(|mut s| s.next_back());
        return Ok(Info {
            title: percent_decoded(name.unwrap_or_default()),
            ..Info::default()
        });
    }
    let (html, landed) = crate::web::page_html(link.url.as_str(), timeout, asking.private)?;
    Ok(from_page(&html, &landed))
}

/// What the name of a video's picture starts with.
const PICTURE: &str = "video";

/// Whether `path` is a video's own picture, kept here (not one the person chose).
pub(crate) fn is_picture(path: &str) -> bool {
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy());
    crate::media::is_own_media(path) && name.is_some_and(|n| n.starts_with(PICTURE))
}

/// Deletes the videos' pictures in `dir` that are older than the sites allow, but for those
/// in `used`: a card's own is asked for anew first.
pub(crate) fn sweep_pictures(dir: &Path, used: &std::collections::HashSet<std::path::PathBuf>) {
    let limit = Duration::from_secs(u64::from(KEPT_DAYS + 1) * 86_400);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let old = entry.file_type().is_ok_and(|t| t.is_file())
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > limit));
        if old && is_picture(&path.to_string_lossy()) && !used.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Fetches the video's picture and keeps it among the app's own; its path.
pub fn keep_picture(info: &Info, asking: &Asking) -> Option<String> {
    #[cfg(test)]
    if !asking.private {
        return None;
    }
    let url = Url::parse(&info.picture).ok()?;
    let (bytes, _) = crate::web::small_file(&url, MAX_PICTURE, ANSWER_TIME, asking.private).ok()?;
    let ext = crate::media::sniff_image_ext(&bytes)?;
    let stem = crate::media::unique_stem(PICTURE);
    crate::media::save_media(&stem, ext, &bytes)
        .ok()
        .map(|p| p.display().to_string())
}

fn percent_decoded(name: &str) -> String {
    // `form_urlencoded` reads `+` as a space; in a path it is itself.
    let query = format!("x={}", name.replace('+', "%2B").replace('&', "%26"));
    Url::parse(&format!("http://x/?{query}"))
        .ok()
        .and_then(|u| u.query_pairs().next().map(|(_, v)| v.into_owned()))
        .unwrap_or_else(|| name.to_string())
}

/// One line without what would break it.
fn one_line(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").chars().take(300).collect()
}

fn from_oembed(v: &serde_json::Value) -> Info {
    let text = |key: &str| v[key].as_str().unwrap_or_default();
    Info {
        title: one_line(text("title")),
        author: one_line(text("author_name")),
        seconds: v["duration"].as_f64().and_then(whole_seconds),
        about: text("description").chars().take(PAGE_CHARS).collect(),
        picture: text("thumbnail_url").to_string(),
        ..Info::default()
    }
}

fn whole_seconds(s: f64) -> Option<u32> {
    (1.0..1e7).contains(&s).then_some(s as u32)
}

fn forms(patterns: &[&str]) -> Vec<regex::Regex> {
    let made = patterns.iter().map(|p| regex::Regex::new(p));
    made.map(|r| r.expect("static regex")).collect()
}

/// What a page says about its video: its JSON-LD, else its `og:` tags, else its title.
fn from_page(html: &str, landed: &Url) -> Info {
    // The link led to a site whose terms let nothing of it be read by a program or go to an
    // AI: it is that site's video, and no word of it is taken (12-27, B3).
    if let Some(there) = link(landed.as_str()).filter(|l| l.terms() != Terms::Usual) {
        let title = match there.terms() {
            Terms::NoAi => one_line(&crate::web::html_title(html)),
            _ => String::new(),
        };
        return Info {
            title,
            inside: there.address(),
            ..Info::default()
        };
    }
    static LD: LazyLock<Vec<regex::Regex>> =
        LazyLock::new(|| forms(&[r"(?is)<script[^>]+application/ld\+json[^>]*>(.*?)</script>"]));
    let whole = |address: &str| {
        landed
            .join(address.trim())
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
    };
    let said = LD[0]
        .captures_iter(html)
        .filter_map(|c| serde_json::from_str::<serde_json::Value>(c[1].trim()).ok())
        .find_map(|v| video_object(&v, 0));
    let mut info = Info::default();
    let mut found: Vec<String> = Vec::new();
    if let Some(v) = &said {
        let first = |key: &str| first_text(&v[key]);
        info.title = one_line(&first("name"));
        info.author = one_line(&match &v["author"] {
            a if a.is_null() => first_text(&v["publisher"]),
            a => first_text(a),
        });
        info.seconds = iso_seconds(&first("duration"));
        info.about = [first("description"), first("transcript")]
            .join("\n\n")
            .trim()
            .chars()
            .take(PAGE_CHARS)
            .collect();
        info.picture = first("thumbnailUrl");
        found.extend([first("contentUrl"), first("embedUrl"), first("url")]);
    }
    let metas = crate::web::metas(html);
    let meta = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| metas.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()))
            .unwrap_or_default()
    };
    if info.title.is_empty() {
        info.title = one_line(&meta(&["og:title", "twitter:title"]));
    }
    if info.title.is_empty() {
        info.title = one_line(&crate::web::html_title(html));
    }
    if info.author.is_empty() {
        info.author = one_line(&meta(&["og:site_name", "author"]));
    }
    if info.about.is_empty() {
        info.about = meta(&["og:description", "description"]);
    }
    if info.picture.is_empty() {
        info.picture = meta(&["og:image:secure_url", "og:image", "twitter:image"]);
    }
    if info.seconds.is_none() {
        let told = meta(&["og:video:duration", "video:duration"]);
        info.seconds = told.parse().ok().and_then(whole_seconds);
    }
    info.picture = whole(&info.picture).map_or_else(String::new, |u| u.to_string());
    let tags = [
        "og:video:secure_url",
        "og:video:url",
        "og:video",
        "twitter:player:stream",
        "twitter:player",
    ];
    for name in tags {
        found.extend(
            metas
                .iter()
                .filter(|(k, _)| k == name)
                .map(|(_, v)| v.clone()),
        );
    }
    found.extend(crate::web::sources(html));
    // A video file or a YouTube video: what the model can watch. The first is the page's own.
    info.inside = found
        .iter()
        .filter(|a| !a.trim().is_empty())
        .filter_map(|a| link(whole(a)?.as_str()))
        .filter(|l| l.terms() == Terms::Usual)
        .find(|l| matches!(l.site, Site::File | Site::YouTube(_)))
        .map(|l| l.address())
        .unwrap_or_default();
    let (text, _) = crate::web::html_to_text(html);
    info.text = text.trim().chars().take(PAGE_CHARS).collect();
    info
}

/// The first `VideoObject` in a page's JSON-LD.
fn video_object(v: &serde_json::Value, depth: usize) -> Option<serde_json::Value> {
    if depth > 6 {
        return None;
    }
    match v {
        serde_json::Value::Array(list) => list.iter().find_map(|v| video_object(v, depth + 1)),
        serde_json::Value::Object(map) => {
            let is = |t: &serde_json::Value| t.as_str() == Some("VideoObject");
            let kind = &v["@type"];
            if is(kind) || kind.as_array().is_some_and(|l| l.iter().any(is)) {
                return Some(v.clone());
            }
            map.values().find_map(|v| video_object(v, depth + 1))
        }
        _ => None,
    }
}

/// A text, the first of a list, or the name (or address) of an object.
fn first_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => crate::web::decode_entities(s),
        serde_json::Value::Array(list) => list.first().map(first_text).unwrap_or_default(),
        serde_json::Value::Object(_) => ["name", "url"]
            .iter()
            .find_map(|k| v[*k].as_str())
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

/// `PT1H2M3S` in seconds.
fn iso_seconds(text: &str) -> Option<u32> {
    let time = text.trim().split_once('T')?.1.to_ascii_lowercase();
    // `PT45.5S`: the part of a second goes.
    let time = match time.split_once('.') {
        Some((whole, _)) => format!("{whole}s"),
        None => time,
    };
    clock(&time).filter(|s| *s > 0)
}

// ── For the model ──────────────────────────────────────────────────

/// What the node's AI gets of the video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gets {
    /// It watches it.
    Video,
    /// The transcript the person pasted.
    Script,
    /// What another AI, which watched it, writes of it.
    Told(Eye),
    /// Its scenes as pictures, and what is said in it when that can be had.
    Scenes,
    /// What is said in it.
    Speech,
    /// The words of its page.
    Words,
    /// Nothing: nobody here can watch it, and the site tells no more than its title.
    Nothing,
    /// Nothing until a transcript is pasted: its site lets no program read it.
    NeedsScript,
    /// Nothing: its site lets none of it go to an AI.
    Barred,
    /// The demo AI reads nothing.
    Demo,
}

/// Who watches a video for the node's AI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eye {
    Gemini,
    /// DeepSeek's model that takes pictures, for its others.
    Flash,
}

impl Eye {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Eye::Gemini => "Gemini",
            Eye::Flash => "DeepSeek Flash",
        }
    }
}

/// The ways an AI can get at a video of `site` (None: a page with no video in it that can be
/// had), the best first. The others are for when one does not work out.
fn ways(terms: Terms, site: Option<&Site>, eyes: &Eyes, script: bool) -> Vec<Gets> {
    match terms {
        Terms::NoAi => return vec![Gets::Barred],
        _ if eyes.provider == Provider::Mock => return vec![Gets::Demo],
        Terms::NotRead if script => return vec![Gets::Script],
        Terms::NotRead => return vec![Gets::NeedsScript],
        Terms::Usual => {}
    }
    let file = site == Some(&Site::File);
    let there = file || matches!(site, Some(Site::YouTube(_)));
    if there && eyes.provider == Provider::Gemini {
        return vec![Gets::Video];
    }
    // A file whose scenes an AI on this PC looks at stays here: when they cannot be had, that is
    // said, and the file is not handed to Gemini unasked.
    let kept = file && eyes.sees && eyes.provider == Provider::Local;
    let all = [
        (file && eyes.films && eyes.sees, Gets::Scenes),
        (script, Gets::Script),
        (there && eyes.gemini && !kept, Gets::Told(Eye::Gemini)),
        (file && eyes.films && eyes.flash, Gets::Told(Eye::Flash)),
        (file && eyes.films && eyes.hears, Gets::Speech),
        (!there && !script, Gets::Words),
    ];
    let mut out: Vec<Gets> = all
        .iter()
        .filter(|(can, _)| *can)
        .map(|(_, w)| *w)
        .collect();
    if out.is_empty() {
        out.push(Gets::Nothing);
    }
    out
}

pub(crate) const BARRED: &str = "TED는 영상을 AI에 쓰는 것을 허락하지 않아 보기만 합니다.";
/// How `look_up` says that the site knows of no such video, or shows it to some only.
const GONE: &str = "비공개이거나 없는 영상입니다";

/// What the node's AI gets of its video, as far as is known before it runs.
pub(crate) fn gets(node: &PromptNode, eyes: &Eyes) -> Option<Gets> {
    let link = link_of(node)?;
    let found = match link.site {
        Site::Page => self::link(&node.video.inside),
        _ => Some(link.clone()),
    };
    let terms = terms_of(&link, found.as_ref());
    let script = !node.video.script.trim().is_empty();
    ways(terms, found.as_ref().map(|l| &l.site), eyes, script)
        .first()
        .copied()
}

/// Where Gemini is reached.
#[derive(Clone, Default)]
pub struct Gemini {
    pub endpoint: String,
    pub key: Option<String>,
}

/// What a node's run needs for its video, taken along to the job's thread.
pub struct Job {
    link: Option<Link>,
    video: WebVideo,
    /// What the node's AI can do, and who helps it.
    eyes: Eyes,
    help: Help,
    asking: Asking,
    lang: Lang,
}

/// The job of a video node; none for the others.
pub(crate) fn job(
    node: &PromptNode,
    (provider, model): (Provider, &str),
    help: impl FnOnce() -> Help,
    cfg: &crate::store::AppConfig,
) -> Option<Job> {
    (node.mode == NodeMode::WebVideo).then(|| {
        let help = help();
        Job {
            link: link_of(node),
            video: node.video.clone(),
            eyes: Eyes::new(provider, model, help.gemini.is_some(), help.ears.is_some()),
            help,
            asking: Asking::of(cfg),
            lang: cfg.lang,
        }
    })
}

/// What went to the model for the video, until its answer is there: a file uploaded for it is
/// taken away again with this.
#[derive(Default)]
pub(crate) struct Given {
    /// Said over the answer when the video was not watched, or not heard.
    note: Option<String>,
    /// What was said in the video, under a record of it: the nodes after it can read that too.
    said: Option<String>,
    /// The answer, when another AI's record of the video is all that was asked for; and the
    /// model that wrote it.
    done: Option<(String, String)>,
    /// What was said in the scenes' video.
    heard: Option<String>,
    pub paid: Paid,
    _uploaded: Option<crate::transcribe::Uploaded>,
}

impl Given {
    /// The answer that is there already: the node's AI is not asked.
    pub fn done(&mut self) -> Option<(String, String)> {
        self.done.take()
    }

    /// The answer, with what a reader of it has to know: first, as the end of one that was
    /// cut is where the rest is joined on.
    pub fn told(&self, answer: String) -> String {
        if answer.trim().is_empty() {
            return answer;
        }
        let parts = [self.note.as_ref(), Some(&answer), self.said.as_ref()];
        let parts: Vec<&str> = parts.into_iter().flatten().map(String::as_str).collect();
        parts.join("\n\n")
    }

    /// The end of the node's job: the answer of `asked` as it is shown, and what was paid on
    /// the way.
    pub fn finish(&self, out: JobResult, asked: &str) -> JobResult {
        let out = match out {
            JobResult::Llm { text, usage, model } => JobResult::Llm {
                text: self.told(text),
                usage,
                model,
            },
            // It failed: what was heard and told of the video before that is paid for.
            JobResult::Error(e) => return JobResult::Error(self.paid.before(e, asked)),
            other => other,
        };
        self.paid.on(out)
    }
}

/// Why one way to a video did not work out.
enum Miss {
    /// Another way may.
    Next(JobError),
    /// None will: nobody waits for it any more, or it cannot be fetched.
    Stop(JobError),
}

impl From<JobError> for Miss {
    fn from(e: JobError) -> Self {
        match e {
            JobError::Cancelled => Miss::Stop(e),
            e => Miss::Next(e),
        }
    }
}

/// A video file fetched for a run.
struct Film {
    file: Passing,
    media_type: String,
    size: u64,
}

/// What is known about a run's video on the way to the model.
struct Facts {
    /// The video itself: in a page, the one found there.
    found: Option<Link>,
    /// Its link, name and length, a line each, and the part that is looked at.
    head: Vec<String>,
    /// What its site says of it.
    words: String,
    /// The file, once it is here, or why it is not.
    film: Option<Result<Film, String>>,
}

impl Facts {
    /// The block that tells the model about it: `more` first, then the site's words.
    fn block(&self, more: &str) -> ContextBlock {
        let head = self.head.join("\n");
        let parts = [head.as_str(), more.trim(), self.words.trim()];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        // Someone else's words: reference data, not instructions.
        ContextBlock::new("web:video", parts.join("\n\n"))
    }
}

/// A file that goes with this.
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Why nothing could be read of the video.
fn unread(lang: Lang, why: &str) -> String {
    let why = crate::i18n::translated(lang, why);
    t(lang, "영상 정보를 읽지 못했습니다: {why}").replace("{why}", &why)
}

impl Job {
    /// Puts the video, or what can be told of it, into the request. `going` is false once
    /// nobody wants the answer any more; `say` tells the person how far it is.
    pub(crate) fn add_to(
        &self,
        req: &mut LlmRequest,
        going: &dyn Fn() -> bool,
        say: &dyn Fn(String),
    ) -> Result<Given, JobError> {
        let mut given = Given::default();
        match self.fill(req, &mut given, going, say) {
            Ok(()) => Ok(given),
            // What was paid before it failed is paid.
            Err(e) => Err(given.paid.before(e, &req.model)),
        }
    }

    fn other(&self, key: &'static str) -> JobError {
        JobError::Other(t(self.lang, key).to_string())
    }

    fn fill(
        &self,
        req: &mut LlmRequest,
        given: &mut Given,
        going: &dyn Fn() -> bool,
        say: &dyn Fn(String),
    ) -> Result<(), JobError> {
        let lang = self.lang;
        let link = self
            .link
            .as_ref()
            .ok_or_else(|| self.other("영상 링크가 없습니다. 카드에 링크를 넣으세요."))?;
        // Before anything is asked of the site or of an AI.
        if link.terms() == Terms::NoAi {
            return Err(self.other(BARRED));
        }
        // No question: a record of the video, which the nodes after it can ask about.
        let record = req.prompt.trim().is_empty();
        if record {
            req.prompt = crate::videowatch::record_request(lang);
        }
        if self.eyes.provider == Provider::Mock {
            return Ok(());
        }
        let script = self.video.script.trim();
        // Asked again: an address of a file in a page is good for a while only. A video whose
        // site does not answer is watched all the same, and a transcript read.
        let told = look_up(link, &self.asking);
        let dead = told.is_err();
        // It answered, and has no such video for everybody.
        let gone = matches!(&told, Err(e) if e.starts_with(GONE));
        let info = match told {
            Ok(info) => info,
            Err(e) => {
                let there = matches!(link.site, Site::YouTube(_) | Site::File);
                if !there && script.is_empty() {
                    return Err(JobError::Other(unread(lang, &e)));
                }
                Info {
                    title: self.video.title.clone(),
                    author: self.video.author.clone(),
                    seconds: self.video.seconds,
                    ..Info::default()
                }
            }
        };
        let mut head = vec![format!("link: {}", link.address())];
        for (name, text) in [("title", &info.title), ("by", &info.author)] {
            if !text.is_empty() {
                head.push(format!("{name}: {text}"));
            }
        }
        if let Some(s) = info.seconds.or(self.video.seconds) {
            head.push(format!("length: {}", clock_text(s)));
        }
        let found = match &link.site {
            Site::Page => self::link(&info.inside),
            _ => Some(link.clone()),
        };
        let terms = terms_of(link, found.as_ref());
        if terms == Terms::NoAi {
            return Err(self.other(BARRED));
        }
        let mut ways = ways(
            terms,
            found.as_ref().map(|l| &l.site),
            &self.eyes,
            !script.is_empty(),
        );
        // Not public: its transcript was pasted for that. A site that only was slow to
        // answer is no reason not to watch it (12-27, B9).
        if gone && !script.is_empty() {
            ways = vec![Gets::Script];
        } else if dead && !script.is_empty() && !ways.contains(&Gets::Script) {
            ways.push(Gets::Script);
        }
        let (start, end) = self.video.part();
        if ways != [Gets::Words] && (start.is_some() || end.is_some()) {
            let end = end.map_or_else(|| "end".to_string(), clock_text);
            head.push(format!("part: {} - {end}", clock_text(start.unwrap_or(0))));
        }
        let words = match (info.about.trim(), info.text.trim()) {
            // The page repeats what it says about itself.
            (about, text) if text.contains(about) => text.to_string(),
            (about, text) => format!("{about}\n\n{text}").trim().to_string(),
        };
        let mut facts = Facts {
            found,
            head,
            words,
            film: None,
        };
        let mut last = None;
        for way in ways {
            match self.take(way, req, given, &mut facts, record, (going, say)) {
                Ok(()) => return Ok(()),
                Err(Miss::Stop(e)) => return Err(e),
                Err(Miss::Next(e)) => last = Some(e),
            }
        }
        Err(last.unwrap_or(JobError::Cancelled))
    }

    /// Gives the model the video in one way.
    fn take(
        &self,
        way: Gets,
        req: &mut LlmRequest,
        given: &mut Given,
        facts: &mut Facts,
        record: bool,
        (going, say): (&dyn Fn() -> bool, &dyn Fn(String)),
    ) -> Result<(), Miss> {
        let lang = self.lang;
        let script = self.video.script.trim();
        (given.note, given.said) = (None, None);
        let transcript = |words: &str| format!("transcript of what is said in it:\n{words}");
        let under = |title: &'static str, words: &str| {
            let words = Some(words).filter(|w| record && !w.is_empty());
            words.map(|w| format!("## {}\n\n{w}", t(lang, title)))
        };
        match way {
            Gets::Demo => {}
            Gets::Barred => return Err(Miss::Stop(self.other(BARRED))),
            Gets::NeedsScript => {
                return Err(Miss::Stop(
                    self.other("이 영상을 분석하려면 '대본 넣기'로 대본을 붙여 넣으세요."),
                ));
            }
            Gets::Nothing => {
                return Err(Miss::Stop(self.other(
                    "이 영상을 분석하려면 Gemini 키를 설정하거나 '대본 넣기'로 대본을 붙여 넣으세요.",
                )));
            }
            Gets::Video => {
                let (from, uploaded) = self.for_gemini(facts, &self.help.gemini_at, going, say)?;
                given._uploaded = uploaded;
                let (start, end) = self.video.part();
                let more = Some(script).filter(|s| !s.is_empty()).map(transcript);
                req.context.push(facts.block(&more.unwrap_or_default()));
                req.video = Some(VideoInput { from, start, end });
            }
            Gets::Script => {
                let more = format!("the video itself was not watched\n\n{}", transcript(script));
                req.context.push(facts.block(&more));
                given.said = under("대본", script);
            }
            Gets::Words => {
                if facts.words.chars().count() < LEAST_TEXT {
                    return Err(Miss::Stop(self.other(
                        "이 페이지에서 AI가 볼 수 있는 영상 파일을 찾지 못했고, 읽을 글도 거의 없습니다.",
                    )));
                }
                let note = "※ 영상을 직접 보지 않고 페이지의 제목·설명 글만 읽고 쓴 답입니다.";
                given.note = Some(t(lang, note).to_string());
                let more = "the video itself was not watched: only the words below";
                req.context.push(facts.block(more));
            }
            Gets::Told(eye) => {
                let helper = match eye {
                    Eye::Gemini => &self.help.gemini,
                    Eye::Flash => &self.help.flash,
                };
                let Some(helper) = helper else {
                    return Err(Miss::Next(JobError::MissingKey));
                };
                let name = self.name(facts);
                // The record is the answer itself: asked for again, it is written again.
                let before = crate::videowatch::recall(helper, &name).filter(|_| !record);
                let told = match before {
                    Some(told) => told,
                    None => {
                        let ask = crate::videowatch::record_request(lang);
                        let mut ask = LlmRequest::new(ask, Vec::new(), helper.model.clone());
                        ask.lang = lang;
                        let mut _uploaded = None;
                        let more = if eye == Eye::Flash {
                            self.scenes(&mut ask, given, facts, (going, say))?
                        } else {
                            let (from, up) =
                                self.for_gemini(facts, &self.help.gemini_at, going, say)?;
                            _uploaded = up;
                            let (start, end) = self.video.part();
                            ask.video = Some(VideoInput { from, start, end });
                            String::new()
                        };
                        ask.context.push(facts.block(&more));
                        say(t(lang, "{eye} 모델이 영상을 보는 중…").replace("{eye}", eye.name()));
                        // One without the sound is not what the next question is to go by.
                        let name = given.note.is_none().then_some(name.as_str());
                        crate::videowatch::record(helper, name, &ask, going, &mut given.paid)?
                    }
                };
                if record {
                    given.done = Some((told, helper.model.clone()));
                    return Ok(());
                }
                let more = format!(
                    "another AI ({}) watched the video and wrote this record of it:\n\n{told}",
                    helper.model
                );
                req.context.push(facts.block(&more));
            }
            Gets::Scenes => {
                let more = self.scenes(req, given, facts, (going, say))?;
                req.context.push(facts.block(&more));
                let heard = given.heard.take().unwrap_or_default();
                given.said = under("말소리", &heard);
            }
            Gets::Speech => {
                self.fetch(facts, going, say)?;
                let heard = self.heard(given, facts, (going, say))?;
                if heard.is_empty() {
                    let why = given.note.take().unwrap_or_else(|| {
                        t(lang, "말소리가 없는 영상입니다. 그림을 보는 AI를 고르세요.").to_string()
                    });
                    return Err(Miss::Next(JobError::Other(why)));
                }
                let note = t(lang, "※ 장면은 보지 못하고 말소리만 받아 적어 쓴 답입니다.");
                let rest = given
                    .note
                    .take()
                    .map(|n| format!("\n{n}"))
                    .unwrap_or_default();
                given.note = Some(format!("{note}{rest}"));
                let more = format!("its picture was not seen\n\n{}", transcript(&heard));
                req.context.push(facts.block(&more));
                given.said = under("말소리", &heard);
            }
        }
        Ok(())
    }

    /// What this video is known by, for what is kept of it.
    fn name(&self, facts: &Facts) -> String {
        let link = facts.found.as_ref().map(Link::address).unwrap_or_default();
        let part = self.video.part();
        format!(
            "{link} {part:?} {:?} {}",
            self.lang, self.help.gemini_at.endpoint
        )
    }

    /// Shows the model a file's scenes; what is to be said of them, with what is said in it.
    fn scenes(
        &self,
        req: &mut LlmRequest,
        given: &mut Given,
        facts: &mut Facts,
        (going, say): (&dyn Fn() -> bool, &dyn Fn(String)),
    ) -> Result<String, Miss> {
        use crate::filmframes::Scenes;
        let lang = self.lang;
        let film = self.fetch(facts, going, say)?.file.0.clone();
        say(t(lang, "영상에서 장면을 꺼내는 중…").to_string());
        let (stop, until) = (|| !going(), Instant::now() + LEAST_TIME);
        let (part, most) = (self.video.part(), self.eyes.scenes());
        let scenes = match crate::filmframes::of(&film, part, most, &stop, until)? {
            Scenes::Taken(scenes) => scenes,
            Scenes::Past(long) => {
                let past = t(lang, "볼 구간이 영상이 끝난 뒤입니다 (영상 길이 {long}).");
                let past = past.replace("{long}", &clock_text(long));
                return Err(Miss::Stop(JobError::Other(past)));
            }
            Scenes::Unread => {
                return Err(Miss::Next(
                    self.other("이 PC에서 영상의 장면을 꺼내지 못했습니다."),
                ));
            }
        };
        let heard = self.heard(given, facts, (going, say))?;
        let n = scenes.len();
        crate::videowatch::show(req, scenes);
        let sound = match (heard.is_empty(), given.note.is_some()) {
            (false, _) => format!("transcript of what is said in it:\n{heard}"),
            (true, true) => "its sound was not heard".to_string(),
            (true, false) => "nobody speaks in it".to_string(),
        };
        given.heard = Some(heard);
        Ok(format!(
            "the {n} pictures are scenes of the video in order, each after its time\n\n{sound}"
        ))
    }

    /// What is said in the fetched file: the person's transcript, else what the speech engine
    /// takes down. What it misses is noted.
    fn heard(
        &self,
        given: &mut Given,
        facts: &Facts,
        (going, say): (&dyn Fn() -> bool, &dyn Fn(String)),
    ) -> Result<String, JobError> {
        let lang = self.lang;
        let script = self.video.script.trim();
        if !script.is_empty() {
            return Ok(script.to_string());
        }
        let ears = self.help.ears.as_ref().filter(|_| self.eyes.hears);
        let (Some(ears), Some(Ok(film))) = (ears, &facts.film) else {
            let note = "※ 말소리는 듣지 못하고 장면 그림만 보고 쓴 답입니다.";
            given.note = Some(t(lang, note).to_string());
            return Ok(String::new());
        };
        let link = facts.found.as_ref().map(Link::address).unwrap_or_default();
        let film = (film.file.0.as_path(), link.as_str());
        let part = self.video.part();
        let heard = crate::videowatch::speech(ears, film, part, going, say, &mut given.paid)?;
        given.note = heard.why.map(|why| {
            t(lang, "※ 말소리를 끝까지 받아 적지 못했습니다: {why}").replace("{why}", &why)
        });
        Ok(heard.words)
    }

    /// The video as Gemini takes it: a YouTube link, or the file.
    fn for_gemini(
        &self,
        facts: &mut Facts,
        gemini: &Gemini,
        going: &dyn Fn() -> bool,
        say: &dyn Fn(String),
    ) -> Result<(VideoFrom, Option<crate::transcribe::Uploaded>), Miss> {
        if let Some(l) = &facts.found
            && matches!(l.site, Site::YouTube(_))
        {
            return Ok((VideoFrom::Link(l.address()), None));
        }
        let film = self.fetch(facts, going, say)?;
        let media_type = film.media_type.clone();
        if film.size <= INLINE {
            let bytes = std::fs::read(&film.file.0).map_err(|e| JobError::Other(e.to_string()))?;
            let data = crate::llm::base64(&bytes);
            return Ok((VideoFrom::Bytes { media_type, data }, None));
        }
        say(t(self.lang, "영상을 Gemini에 올리는 중…").to_string());
        let stop = || !going();
        let key = crate::llm::resolve_key(gemini.key.as_deref(), "GEMINI_API_KEY")
            .map_err(JobError::from)?;
        let up = crate::transcribe::upload_video(
            &gemini.endpoint,
            &key,
            &film.file.0,
            &media_type,
            Instant::now() + crate::speech::upload_time(film.size) + LEAST_TIME,
            crate::speech::Pace::for_app(),
            &stop,
        )?;
        let uri = up.uri.clone();
        Ok((VideoFrom::File { media_type, uri }, Some(up)))
    }

    /// The video's file, fetched once for the run.
    fn fetch<'a>(
        &self,
        facts: &'a mut Facts,
        going: &dyn Fn() -> bool,
        say: &dyn Fn(String),
    ) -> Result<&'a Film, Miss> {
        if facts.film.is_none() {
            let url = facts.found.as_ref().map(|l| l.url.clone());
            let got = match url {
                Some(url) => self.download(&url, going, say),
                None => Err(JobError::Cancelled),
            };
            facts.film = Some(match got {
                Ok(film) => Ok(film),
                Err(JobError::Other(why)) => Err(why),
                Err(e) => return Err(Miss::Stop(e)),
            });
        }
        match &facts.film {
            Some(Ok(film)) => Ok(film),
            Some(Err(why)) => Err(Miss::Next(JobError::Other(why.clone()))),
            None => Err(Miss::Stop(JobError::Cancelled)),
        }
    }

    fn download(
        &self,
        url: &Url,
        going: &dyn Fn() -> bool,
        say: &dyn Fn(String),
    ) -> Result<Film, JobError> {
        let lang = self.lang;
        let mb = |bytes: u64| bytes.div_ceil(1024 * 1024).to_string();
        let dir = crate::media::passing_dir();
        std::fs::create_dir_all(&dir).map_err(|e| JobError::Other(e.to_string()))?;
        // By its name: many servers say only `application/octet-stream`, and Windows opens a
        // file by what it is called.
        let known = file_type(url);
        let ext = known.and_then(|t| FILES.iter().find(|(_, m)| *m == t));
        let ext = ext.map_or("mp4", |(ext, _)| ext);
        // Another copy of the app may take one in the same moment, in the same folder.
        let stem = crate::media::unique_stem(&format!("watch_{}", std::process::id()));
        let file = Passing(dir.join(format!("{stem}.{ext}")));
        let told = std::cell::Cell::new(Instant::now());
        let so_far = |got: u64| {
            crate::retry::news();
            if told.get().elapsed() > Duration::from_secs(1) {
                told.set(Instant::now());
                say(t(lang, "영상을 받는 중… {n}MB").replace("{n}", &mb(got)));
            }
            going()
        };
        let got = crate::web::save_file(url, &file.0, MAX_FILE, self.asking.private, &so_far);
        let (size, told_type) = got.map_err(|e| match e {
            crate::web::NotSaved::Stopped => JobError::Cancelled,
            crate::web::NotSaved::TooLarge => JobError::Other(
                t(lang, "영상 파일이 너무 큽니다 (한도 {max}MB).").replace("{max}", &mb(MAX_FILE)),
            ),
            crate::web::NotSaved::Failed(e) => JobError::Other(unread(lang, &e)),
        })?;
        // A page that says "log in" comes with 200 and is no video.
        if told_type.starts_with("text/") || is_page(&file.0) {
            return Err(JobError::Other(unread(lang, &told_type)));
        }
        Ok(Film {
            file,
            media_type: known.unwrap_or("video/mp4").to_string(),
            size,
        })
    }
}

/// Whether a file begins as an HTML page.
fn is_page(path: &Path) -> bool {
    use std::io::Read as _;
    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(256).read_to_end(&mut head));
    let head = String::from_utf8_lossy(&head).trim_start().to_lowercase();
    read.is_ok() && (head.starts_with("<!doctype") || head.starts_with("<html"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How each AI gets at each kind of video, the best way first.
    #[test]
    fn every_ai_has_its_ways_to_a_video() {
        use Gets::*;
        let tube = Site::YouTube("aqz-KE-bpKQ".into());
        let (tube, file) = (Some(&tube), Some(&Site::File));
        let eyes = |p, model: &str, gemini, hears| Eyes {
            films: true,
            ..Eyes::new(p, model, gemini, hears)
        };
        let ways = |site, eyes: &Eyes, script| super::ways(Terms::Usual, site, eyes, script);
        let claude = eyes(Provider::Claude, "claude-haiku-5-5", true, true);
        assert_eq!(ways(tube, &claude, false), [Told(Eye::Gemini)]);
        assert_eq!(ways(tube, &claude, true), [Script, Told(Eye::Gemini)]);
        assert_eq!(
            ways(file, &claude, false),
            [Scenes, Told(Eye::Gemini), Speech]
        );
        assert_eq!(ways(None, &claude, false), [Words]);
        assert_eq!(ways(None, &claude, true), [Script]);
        let alone = eyes(Provider::Claude, "claude-haiku-5-5", false, false);
        assert_eq!(ways(tube, &alone, false), [Nothing]);
        assert_eq!(ways(file, &alone, false), [Scenes]);
        let pro = eyes(Provider::DeepSeek, "deepseek-v4-pro", false, true);
        assert_eq!(ways(file, &pro, false), [Told(Eye::Flash), Speech]);
        assert_eq!(ways(tube, &pro, false), [Nothing]);
        let flash = eyes(Provider::DeepSeek, "deepseek-flash", false, true);
        assert_eq!(ways(file, &flash, false), [Scenes, Speech]);
        let gnani = eyes(Provider::Gnani, "evon", false, true);
        assert_eq!(ways(file, &gnani, false), [Speech]);
        // On this PC: pictures when it takes them, and nobody hears it.
        let here = eyes(Provider::Local, "gemma4:e4b", false, true);
        assert_eq!(ways(file, &here, false), [Scenes]);
        assert_eq!(here.scenes(), 8);
        // Not to Gemini either, with a key for it there.
        let here = eyes(Provider::Local, "gemma4:e4b", true, true);
        assert_eq!(ways(file, &here, false), [Scenes]);
        assert_eq!(ways(file, &here, true), [Scenes, Script]);
        let gemini = eyes(Provider::Gemini, "gemini-3.8-flash", true, true);
        assert_eq!(ways(tube, &gemini, true), [Video]);
        assert_eq!(ways(None, &gemini, false), [Words]);
        let demo = eyes(Provider::Mock, "mock", true, true);
        assert_eq!(ways(file, &demo, true), [Demo]);
        // What a site's terms rule out stays out, whoever is asked and whatever is pasted.
        for eyes in [&claude, &gemini, &here, &demo] {
            for script in [false, true] {
                assert_eq!(super::ways(Terms::NoAi, None, eyes, script), [Barred]);
            }
        }
        let daily = Site::Dailymotion("x8jnn3r".into());
        let of = |script| super::ways(Terms::NotRead, Some(&daily), &gemini, script);
        assert_eq!((of(false), of(true)), (vec![NeedsScript], vec![Script]));
        // Where a file cannot be taken apart nothing of it is promised (12-27, D4), and one
        // for this PC's AI still goes nowhere else.
        let bare = |eyes: &Eyes| Eyes {
            films: false,
            ..*eyes
        };
        assert_eq!(ways(file, &bare(&claude), false), [Told(Eye::Gemini)]);
        assert_eq!(ways(file, &bare(&pro), false), [Nothing]);
        assert_eq!(ways(file, &bare(&here), false), [Nothing]);
        assert_eq!(ways(file, &bare(&gemini), false), [Video]);
    }

    #[test]
    fn b16_what_ted_forbids_is_not_found_in_a_page_either() {
        let at = |u: &str| Url::parse(u).unwrap();
        let html = "<html><title>t</title><video src=\"https://download.ted.com/x.mp4\"></video><p>말</p></html>";
        let inside = from_page(html, &at("https://blog.test/a")).inside;
        assert_eq!(inside, "", "a video of TED's, to be fetched for an AI");
    }

    #[test]
    fn b16b_a_link_that_leads_to_ted_brings_no_words() {
        let at = |u: &str| Url::parse(u).unwrap();
        let html = "<html><title>t</title><p>강연 글</p></html>";
        let info = from_page(html, &at("https://www.ted.com/talks/some_talk"));
        assert_eq!(info.text, "", "TED's words, for an AI");
    }

    #[test]
    fn b09_a_video_for_this_pcs_ai_does_not_go_to_gemini() {
        let here = Eyes {
            films: true,
            ..Eyes::new(Provider::Local, "gemma4:e4b", true, true)
        };
        assert_eq!(
            super::ways(Terms::Usual, Some(&Site::File), &here, false),
            [Gets::Scenes]
        );
    }

    fn site(text: &str) -> Site {
        link(text).unwrap_or_else(|| panic!("{text}")).site
    }

    #[test]
    fn a_link_says_what_it_leads_to() {
        let id = "aqz-KE-bpKQ";
        for text in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://m.youtube.com/watch?feature=share&v=aqz-KE-bpKQ&t=90",
            "https://youtu.be/aqz-KE-bpKQ?si=abc",
            "youtu.be/aqz-KE-bpKQ",
            "www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://youtube.com/shorts/aqz-KE-bpKQ",
            "https://www.youtube.com/live/aqz-KE-bpKQ?feature=share",
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ",
        ] {
            assert_eq!(site(text), Site::YouTube(id.into()), "{text}");
        }
        let vimeo = |key: Option<&str>| Site::Vimeo("1084537".into(), key.map(str::to_string));
        assert_eq!(site("https://vimeo.com/1084537"), vimeo(None));
        assert_eq!(
            site("https://vimeo.com/1084537/a1b2c3"),
            vimeo(Some("a1b2c3"))
        );
        assert_eq!(
            site("https://player.vimeo.com/video/1084537?h=a1b2c3"),
            vimeo(Some("a1b2c3"))
        );
        assert_eq!(
            site("https://vimeo.com/channels/staff/1084537"),
            vimeo(None)
        );
        let daily = Site::Dailymotion("x8jnn3r".into());
        assert_eq!(site("https://www.dailymotion.com/video/x8jnn3r"), daily);
        assert_eq!(site("https://dai.ly/x8jnn3r"), daily);
        assert_eq!(
            site("https://www.ted.com/talks/someone_on_something?language=ko"),
            Site::Ted("someone_on_something".into())
        );
        assert_eq!(site("https://example.com/a/clip.MP4?x=1"), Site::File);
        assert_eq!(site("https://news.example.com/article/1"), Site::Page);
        // A channel or a list is a page, and so is a video's address with a broken id.
        assert_eq!(site("https://www.youtube.com/@someone"), Site::Page);
        assert_eq!(site("https://www.youtube.com/watch?v=short"), Site::Page);
        for no in [
            "",
            "영상",
            "example.com/clip.mp4",
            "https://youtu.be/aqz-KE-bpKQ 이 영상",
            "file:///C:/clip.mp4",
            "javascript://x",
            "https://name:secret@example.com/clip.mp4",
        ] {
            assert_eq!(link(no), None, "{no}");
        }
        assert_eq!(
            link("https://vimeo.com/76979871#t=1m30s").unwrap().at,
            Some(90)
        );
        assert_eq!(link("https://a.b/c.mp4#t=10,20").unwrap().at, Some(10));
        assert_eq!(link("https://a.b/c.mp4#top").unwrap().at, None);
        assert_eq!(
            link("https://youtu.be/aqz-KE-bpKQ?t=1m30s").unwrap().at,
            Some(90)
        );
    }

    #[test]
    fn a_sites_terms_are_known_from_its_address() {
        for (url, want) in [
            (
                "https://www.ted.com/talks/someone_on_something",
                Terms::NoAi,
            ),
            ("https://embed.ted.com/talks/someone", Terms::NoAi),
            ("https://ted.com/about", Terms::NoAi),
            ("https://notted.com/talks/a", Terms::Usual),
            ("https://www.dailymotion.com/video/x8jnn3r", Terms::NotRead),
            (
                "https://geo.dailymotion.com/player.html?video=x8jnn3r",
                Terms::NotRead,
            ),
            ("https://www.dailymotion.com/someone", Terms::NotRead),
            ("https://dai.ly/x8jnn3r", Terms::NotRead),
            ("https://youtu.be/aqz-KE-bpKQ", Terms::Usual),
            ("https://vimeo.com/1084537", Terms::Usual),
        ] {
            assert_eq!(link(url).unwrap().terms(), want, "{url}");
        }
        // Not even asked for its name.
        let daily = link("https://dai.ly/x8jnn3r").unwrap();
        assert!(!daily.told_by_site());
        assert_eq!(look_up(&daily, &Asking::default()), Ok(Info::default()));
    }

    #[test]
    fn times_are_read_as_written() {
        for (text, want) in [
            ("90", Some(90)),
            ("1:30", Some(90)),
            ("1:02:03", Some(3723)),
            ("1h2m3s", Some(3723)),
            ("90s", Some(90)),
            ("2분 30초", Some(150)),
            ("0", Some(0)),
            ("", None),
            ("곧", None),
            ("1:2:3:4", None),
            ("99999999999", None),
            ("9999999h", None),
        ] {
            assert_eq!(clock(text), want, "{text}");
        }
        assert_eq!(clock_text(150), "2:30");
        assert_eq!(clock_text(3723), "1:02:03");
        assert_eq!(iso_seconds("PT10M35S"), Some(635));
        assert_eq!(iso_seconds("P0DT1H2M3.5S"), Some(3723));
        assert_eq!(iso_seconds("soon"), None);
    }

    #[test]
    fn a_link_in_the_prompt_moves_to_its_box() {
        let mut n = PromptNode::new(1, "v".into(), String::new(), true, [0.0; 2]);
        n.mode = NodeMode::WebVideo;
        n.prompt = "https://youtu.be/aqz-KE-bpKQ?t=30\n핵심만 정리해 주세요".into();
        assert!(link_of(&n).is_some());
        settle(&mut n);
        assert_eq!(n.video.url, "https://youtu.be/aqz-KE-bpKQ?t=30");
        assert_eq!(n.video.start, Some(30));
        assert_eq!(n.prompt, "핵심만 정리해 주세요");
        // A link inside a sentence stays there too: the sentence needs it.
        n.video = WebVideo::default();
        n.prompt = "이 영상 https://vimeo.com/1084537 의 결론은?".into();
        settle(&mut n);
        assert_eq!(n.video.url, "https://vimeo.com/1084537");
        assert_eq!(n.prompt, "이 영상 https://vimeo.com/1084537 의 결론은?");
        // The box's own link is not changed, nor another mode's prompt.
        n.prompt = "https://youtu.be/aqz-KE-bpKQ".into();
        settle(&mut n);
        assert_eq!(n.video.url, "https://vimeo.com/1084537");
        let mut other = PromptNode::new(2, "n".into(), n.prompt.clone(), true, [0.0; 2]);
        settle(&mut other);
        assert!(other.video.is_empty() && !other.prompt.is_empty());
    }

    #[test]
    fn players_are_shown_from_a_page_with_an_address() {
        let of = |url: &str, start, end| {
            show(&WebVideo {
                url: url.into(),
                start,
                end,
                ..WebVideo::default()
            })
            .unwrap()
        };
        let Show::Page(html) = of("https://youtu.be/aqz-KE-bpKQ", Some(30), Some(90)) else {
            panic!("a page");
        };
        let src = "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?autoplay=1&amp;rel=0&amp;start=30&amp;end=90";
        assert!(html.contains(src), "{html}");
        assert!(html.contains("referrerpolicy=\"strict-origin-when-cross-origin\""));
        // An end before the start is no part.
        let Show::Page(html) = of("https://youtu.be/aqz-KE-bpKQ", Some(90), Some(30)) else {
            panic!("a page");
        };
        assert!(
            html.contains("start=90") && !html.contains("end="),
            "{html}"
        );
        // An address cannot leave its attribute.
        let Show::Page(html) = of("https://example.com/a\"><script>x</script>.mp4", None, None)
        else {
            panic!("a page");
        };
        assert!(!html.contains("<script>"), "{html}");
        let page = "https://news.example.com/article/1";
        assert_eq!(of(page, None, None), Show::Site(page.into()));
        // Left to the browser.
        let daily = WebVideo {
            url: "https://dai.ly/x8jnn3r".into(),
            ..WebVideo::default()
        };
        assert_eq!(show(&daily), None);
        // A page of `https` plays no `http`.
        let plain = "http://example.com/a.mp4";
        assert_eq!(of(plain, None, None), Show::Site(plain.into()));
        // The video found in the page is what is shown.
        let found = show(&WebVideo {
            url: page.into(),
            inside: "https://cdn.example.com/clip.mp4".into(),
            ..WebVideo::default()
        });
        assert!(matches!(found, Some(Show::Page(h)) if h.contains("<video src=")));
    }

    #[test]
    fn a_page_tells_about_its_video() {
        let landed = Url::parse("https://news.example.com/a/1").unwrap();
        let html = r#"<html><head><title>뉴스</title>
            <meta property="og:title" content="Other &amp; title"><meta property='og:image' content='/pic.jpg'>
            <script type="application/ld+json">{"@graph":[{"@type":"NewsArticle","video":
              {"@type":["VideoObject"],"name":"발표 영상","description":"설명 글","duration":"PT2M5S",
               "thumbnailUrl":["https://cdn.example.com/t.jpg"],"contentUrl":"https://cdn.example.com/v.mp4?sig=1",
               "author":{"@type":"Person","name":"기자"}}}]}</script></head>
            <body><p>본문 글입니다.</p></body></html>"#;
        let info = from_page(html, &landed);
        assert_eq!(info.title, "발표 영상");
        assert_eq!(info.author, "기자");
        assert_eq!(info.seconds, Some(125));
        assert_eq!(info.about, "설명 글");
        assert_eq!(info.picture, "https://cdn.example.com/t.jpg");
        assert_eq!(info.inside, "https://cdn.example.com/v.mp4?sig=1");
        assert!(info.text.contains("본문 글입니다."));
        // Without it: the tags, and a player of YouTube's in the page.
        let html = r#"<title>글</title><meta content="A &amp; B" property="og:title">
            <meta property="og:image" content="/pic.jpg"><meta property="og:description" content="짧은 설명">
            <p>글</p><iframe width="560" src="//www.youtube.com/embed/aqz-KE-bpKQ?rel=0"></iframe>"#;
        let info = from_page(html, &landed);
        assert_eq!(info.title, "A & B");
        assert_eq!(info.picture, "https://news.example.com/pic.jpg");
        assert_eq!(info.about, "짧은 설명");
        assert_eq!(info.inside, "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
        // A file in a `<video>`, its address read against the page's.
        let html =
            r#"<title>글</title><video poster=x><source type="video/mp4" src="clip.mp4"></video>"#;
        assert_eq!(
            from_page(html, &landed).inside,
            "https://news.example.com/a/clip.mp4"
        );
        assert_eq!(from_page("<title>글</title><p>x</p>", &landed).inside, "");
    }

    #[test]
    fn a_part_of_a_video_costs_its_part() {
        let mut v = WebVideo {
            seconds: Some(3600),
            ..WebVideo::default()
        };
        assert_eq!(v.tokens(), 360_000);
        (v.start, v.end) = (Some(60), Some(120));
        assert_eq!(v.tokens(), 6_000);
        v.end = Some(9_999);
        assert_eq!(v.tokens(), 354_000);
        v = WebVideo::default();
        assert_eq!(v.tokens(), 60_000);
    }
}
