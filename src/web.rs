//! Web search APIs and a small crawler for the web node modes.
//!
//! Search: DuckDuckGo (no key, HTML results page), Brave Search, Tavily, Serper (Google).
//! Crawl: fetches pages, keeps readable text, optionally follows same-site links. Internal
//! addresses (loopback, private, link-local) are refused by default through the DNS resolver,
//! so redirects and DNS rebinding can't reach them either.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read as _;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::Url;

const USER_AGENT: &str = concat!("SymphonyCanvas/", env!("CARGO_PKG_VERSION"), " (+web node)");
/// Bytes read from one page at most.
const PAGE_LIMIT: u64 = 2 * 1024 * 1024;
/// A PDF is read whole or not at all: its index is at its end.
const PDF_LIMIT: u64 = 20 * 1024 * 1024;
/// How long one PDF may take to be read.
const PDF_TIME: Duration = Duration::from_secs(20);
/// Characters of text kept per page and in total.
const PAGE_TEXT: usize = 8_000;
const TOTAL_TEXT: usize = 40_000;

/// Search API.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum SearchProvider {
    /// No key: DuckDuckGo's HTML results page.
    #[default]
    DuckDuckGo,
    Brave,
    Tavily,
    Serper,
    /// DeepSeek's search API, with the DeepSeek provider key.
    DeepSeek,
}

impl SearchProvider {
    pub const ALL: [SearchProvider; 5] = [
        SearchProvider::DuckDuckGo,
        SearchProvider::Brave,
        SearchProvider::Tavily,
        SearchProvider::Serper,
        SearchProvider::DeepSeek,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Brave => "Brave Search",
            Self::Tavily => "Tavily",
            Self::Serper => "Serper (Google)",
            Self::DeepSeek => "DeepSeek",
        }
    }

    /// Environment variable read when no key is entered. Empty for DuckDuckGo.
    pub fn key_env(&self) -> &'static str {
        match self {
            Self::DuckDuckGo => "",
            Self::Brave => "BRAVE_API_KEY",
            Self::Tavily => "TAVILY_API_KEY",
            Self::Serper => "SERPER_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
        }
    }

    pub fn needs_key(&self) -> bool {
        *self != Self::DuckDuckGo
    }

    /// Whether its results may be kept for the next time the same is asked. Brave's terms
    /// allow no storing or caching past the use they were fetched for.
    pub fn may_keep_results(&self) -> bool {
        *self != Self::Brave
    }
}

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// Runs a search. `key` falls back to the provider's environment variable.
pub fn search(
    provider: SearchProvider,
    key: Option<&str>,
    query: &str,
    max: usize,
    timeout: Duration,
) -> Result<Vec<SearchHit>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("검색어가 비어 있습니다".to_string());
    }
    let max = max.clamp(1, 20);
    let key = key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var(provider.key_env())
                .ok()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
        });
    if provider.needs_key() && key.is_none() {
        // DeepSeek search has no field of its own: it takes the DeepSeek provider's key.
        let how = if provider == SearchProvider::DeepSeek {
            "{} API 키가 없습니다. 설정 > AI에서 공급자 DeepSeek의 키를 입력하거나 {} 환경 변수를 지정하세요"
        } else {
            "{} API 키가 없습니다. 설정 > 웹·파일에서 입력하거나 {} 환경 변수를 지정하세요"
        };
        return Err(how
            .replacen("{}", provider.label(), 1)
            .replacen("{}", provider.key_env(), 1));
    }
    let keyed = provider.needs_key();
    let client = kept_client(Built::Search, keyed, timeout, || {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .user_agent(USER_AGENT);
        // Brave's and Serper's keys ride in their own headers, which reqwest keeps across a
        // redirect to another host: a keyed search follows only same-origin redirects.
        if keyed {
            builder = builder.redirect(crate::http::same_origin_redirects());
        }
        builder.build().map_err(|e| e.to_string())
    })?;
    let key = key.unwrap_or_default();
    let send = |req: reqwest::blocking::RequestBuilder| -> Result<String, String> {
        let resp = send_again(req, 2).map_err(|e| crate::http::why(&e))?;
        let status = resp.status();
        let body = resp.text().map_err(|e| crate::http::why(&e))?;
        if !status.is_success() {
            let short: String = body.chars().take(200).collect();
            return Err(format!("검색 API 오류({}): {short}", status.as_u16()));
        }
        Ok(body)
    };
    let hits = match provider {
        SearchProvider::DuckDuckGo => {
            DDG_PACE.wait_turn()?;
            let body = send(client.get(with_params(
                "https://html.duckduckgo.com/html/",
                &[("q", query)],
            )?))?;
            let hits = duckduckgo_hits(&body);
            if hits.is_err() {
                DDG_PACE.blocked(std::time::Instant::now());
            }
            hits?
        }
        SearchProvider::Brave => {
            let body = send(
                client
                    .get(with_params(
                        "https://api.search.brave.com/res/v1/web/search",
                        &[("q", query), ("count", &max.to_string())],
                    )?)
                    .header("Accept", "application/json")
                    .header("X-Subscription-Token", key),
            )?;
            parse_json_hits(&body, &["web", "results"], "title", "url", "description")
        }
        SearchProvider::Tavily => {
            let body = send(
                client
                    .post("https://api.tavily.com/search")
                    .bearer_auth(&key)
                    .json(&serde_json::json!({
                        "query": query,
                        "max_results": max,
                        "search_depth": "basic",
                    })),
            )?;
            parse_json_hits(&body, &["results"], "title", "url", "content")
        }
        SearchProvider::Serper => {
            let body = send(
                client
                    .post("https://google.serper.dev/search")
                    .header("X-API-KEY", key)
                    .json(&serde_json::json!({"q": query, "num": max})),
            )?;
            parse_json_hits(&body, &["organic"], "title", "link", "snippet")
        }
        SearchProvider::DeepSeek => {
            let body = send(
                client
                    .post(DEEPSEEK_SEARCH)
                    .bearer_auth(&key)
                    .json(&serde_json::json!({"query": query, "count": max})),
            )?;
            deepseek_hits(&body)
        }
    };
    let mut hits = hits;
    hits.truncate(max);
    Ok(hits)
}

/// DeepSeek's results: the `summary` (600-800 characters) is the part written for models,
/// the `snippet` is for a screen.
fn deepseek_hits(body: &str) -> Vec<SearchHit> {
    parse_json_hits(body, &["results"], "title", "url", "summary")
}

/// DeepSeek's search endpoint ($0.75 per 1,000 answered searches).
const DEEPSEEK_SEARCH: &str = "https://api.deepseek.com/v1/tools/search";

/// A URL with its query string encoded.
fn with_params(base: &str, params: &[(&str, &str)]) -> Result<Url, String> {
    Url::parse_with_params(base, params).map_err(|e| e.to_string())
}

/// Results from a JSON API: the array at `path`, with the given field names.
fn parse_json_hits(
    body: &str,
    path: &[&str],
    title: &str,
    url: &str,
    snippet: &str,
) -> Vec<SearchHit> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut cur = &v;
    for p in path {
        cur = &cur[*p];
    }
    cur.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|it| {
                    let u = it[url].as_str()?.to_string();
                    Some(SearchHit {
                        title: it[title].as_str().unwrap_or(&u).trim().to_string(),
                        url: u,
                        snippet: it[snippet].as_str().unwrap_or("").trim().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What a DuckDuckGo page found. Too many searches in a short time get a "202 Accepted"
/// page with a bot check instead of results; that is an error, not "no results" (which
/// was also kept for hours as if it were the answer).
pub fn duckduckgo_hits(html: &str) -> Result<Vec<SearchHit>, String> {
    let hits = parse_duckduckgo(html);
    if hits.is_empty() && html.contains("anomaly-modal") {
        return Err(DDG_BLOCKED.to_string());
    }
    Ok(hits)
}

pub const DDG_BLOCKED: &str = "DuckDuckGo가 잠시 검색을 막았습니다(짧은 시간에 검색이 많음). \
     몇 분 뒤 다시 하거나 설정 > 웹·파일에서 키가 있는 검색 API를 고르세요";

/// One DuckDuckGo search at a time, this far apart, across the app: a fact check searches
/// every claim at once, and a burst of eight got this PC blocked within seconds. Once
/// blocked, nothing is sent for a while: asking on only kept the block going (a fact check
/// spent 13 s sending seven more searches into it).
pub(crate) struct Pace {
    gap: Duration,
    rest: Duration,
    next: std::sync::Mutex<Option<std::time::Instant>>,
    blocked_until: std::sync::Mutex<Option<std::time::Instant>>,
}

pub(crate) static DDG_PACE: Pace = Pace::new(Duration::from_millis(1500), Duration::from_secs(120));

impl Pace {
    pub(crate) const fn new(gap: Duration, rest: Duration) -> Self {
        Self {
            gap,
            rest,
            next: std::sync::Mutex::new(None),
            blocked_until: std::sync::Mutex::new(None),
        }
    }

    /// How long a search asked for `now` waits; books its turn.
    pub(crate) fn book(&self, now: std::time::Instant) -> Duration {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let start = next.map_or(now, |n| n.max(now));
        *next = Some(start + self.gap);
        start - now
    }

    /// The service said "blocked" at `now`.
    pub(crate) fn blocked(&self, now: std::time::Instant) {
        *self.blocked_until.lock().unwrap_or_else(|e| e.into_inner()) = Some(now + self.rest);
    }

    /// Still resting from a block at `now`.
    pub(crate) fn resting(&self, now: std::time::Instant) -> bool {
        self.blocked_until
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|until| now < until)
    }

    /// Waits for this search's turn; an error, at once, while resting from a block.
    pub(crate) fn wait_turn(&self) -> Result<(), String> {
        if self.resting(std::time::Instant::now()) {
            return Err(DDG_BLOCKED.to_string());
        }
        let wait = self.book(std::time::Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        // A search booked before the block came in does not go out into it.
        if self.resting(std::time::Instant::now()) {
            return Err(DDG_BLOCKED.to_string());
        }
        Ok(())
    }
}

/// DuckDuckGo HTML results: `result__a` links (redirects carrying the target in `uddg`)
/// and `result__snippet` texts.
pub fn parse_duckduckgo(html: &str) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("class=\"result__a\"") {
        let block_start = rest[..i].rfind("<a").unwrap_or(i);
        let tag_end = match rest[i..].find('>') {
            Some(e) => i + e,
            None => break,
        };
        let tag = &rest[block_start..tag_end];
        let close = rest[tag_end..]
            .find("</a>")
            .map(|e| tag_end + e)
            .unwrap_or(rest.len());
        let title = html_to_text(rest.get(tag_end + 1..close).unwrap_or("")).0;
        let href = attr(tag, "href").unwrap_or_default();
        let url = ddg_target(&href);
        let after = &rest[close..];
        let next_result = after.find("class=\"result__a\"").unwrap_or(after.len());
        let snippet = after[..next_result]
            .find("class=\"result__snippet\"")
            .and_then(|s| {
                let from = s + after[s..].find('>')? + 1;
                let to = from + after[from..].find("</a>")?;
                Some(html_to_text(&after[from..to]).0)
            })
            .unwrap_or_default();
        if !url.is_empty() && !url.contains("duckduckgo.com/y.js") {
            hits.push(SearchHit {
                title: title.trim().to_string(),
                url,
                snippet: snippet.trim().to_string(),
            });
        }
        rest = &rest[close..];
    }
    hits
}

/// The real target of a DuckDuckGo redirect link (`//duckduckgo.com/l/?uddg=...`).
fn ddg_target(href: &str) -> String {
    let href = decode_entities(href);
    let full = if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href.clone()
    };
    match Url::parse(&full) {
        Ok(u) if u.path().starts_with("/l/") => u
            .query_pairs()
            .find(|(k, _)| k == "uddg")
            .map(|(_, v)| v.into_owned())
            .unwrap_or(full),
        _ => full,
    }
}

/// A web address (http or https, any case): the only kind a source links to.
pub(crate) fn is_web_address(url: &str) -> bool {
    let head: String = url
        .trim_start()
        .chars()
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("https://") || head.starts_with("http://")
}

/// How many results a `format_hits` text lists: `[1]`, `[2]` … at the start of a line.
pub fn listed_hits(text: &str) -> usize {
    text.lines().fold(0, |n, line| {
        n + usize::from(line.starts_with(&format!("[{}] ", n + 1)))
    })
}

/// The numbered list a model and a reader get of search results.
pub fn format_hits(hits: &[SearchHit]) -> String {
    hits.iter()
        .enumerate()
        .map(|(i, h)| {
            if h.snippet.is_empty() {
                format!("[{}] {}\n{}", i + 1, h.title, h.url)
            } else {
                format!("[{}] {}\n{}\n{}", i + 1, h.title, h.url, h.snippet)
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ───────────────────────────── crawl ─────────────────────────────

/// Crawl settings.
#[derive(Clone, Copy, Debug)]
pub struct CrawlOptions {
    /// Link hops to follow from the start pages (0 = only the pages listed).
    pub depth: u32,
    /// Pages fetched in total.
    pub max_pages: u32,
    /// Allow loopback / private / link-local addresses (intranet pages).
    pub allow_private: bool,
}

/// Whether an address is on the open internet.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                // Carrier-grade NAT 100.64.0.0/10 and 0.0.0.0/8.
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
                || o[0] == 0
                // IETF protocol assignments 192.0.0.0/24, benchmarking 198.18.0.0/15,
                // reserved 240.0.0.0/4.
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xFE) == 18)
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let embedded = |hi: u16, lo: u16| {
                std::net::Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
            };
            // Addresses that carry an IPv4 one: NAT64 64:ff9b::/96, IPv4-compatible ::a.b.c.d
            // and 6to4 2002::/16 must be as public as that IPv4 address.
            if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || (seg[..6] == [0; 6] && seg[6] != 0) {
                return is_public_ip(IpAddr::V4(embedded(seg[6], seg[7])));
            }
            if seg[0] == 0x2002 {
                return is_public_ip(IpAddr::V4(embedded(seg[1], seg[2])));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7, link-local fe80::/10, site-local fec0::/10.
                || (seg[0] & 0xFE00) == 0xFC00
                || (seg[0] & 0xFFC0) == 0xFE80
                || (seg[0] & 0xFFC0) == 0xFEC0)
        }
    }
}

/// DNS resolver that drops internal addresses, so a public name, a redirect or a rebinding
/// answer can't lead the crawler into the local network.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = (host.as_str(), 0)
                .to_socket_addrs()?
                .filter(|a| is_public_ip(a.ip()))
                .collect();
            if addrs.is_empty() {
                return Err(format!("내부 주소라서 막았습니다: {host}").into());
            }
            let it: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(it)
        })
    }
}

/// IP-literal hosts bypass DNS, so they are checked here (start URLs and redirects).
fn literal_ip_blocked(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(ip) => !is_public_ip(ip),
        Err(_) => {
            let d = bare.trim_end_matches('.').to_ascii_lowercase();
            d == "localhost" || d.ends_with(".localhost")
        }
    }
}

/// What a kept client was built for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Built {
    Search,
    Crawl,
    Http,
}

/// A client built once per kind, setting and time limit. Each new blocking client starts
/// its own thread and runtime and sets up TLS: a fact check built one per claim and page.
fn kept_client(
    kind: Built,
    flag: bool,
    timeout: Duration,
    make: impl FnOnce() -> Result<reqwest::blocking::Client, String>,
) -> Result<reqwest::blocking::Client, String> {
    KEPT_CLIENTS.get((kind, flag, timeout.as_millis()), make)
}

static KEPT_CLIENTS: crate::http::Clients<(Built, bool, u128)> = crate::http::Clients::new();

/// The next request makes its client anew (see `http::lost_touch`).
pub(crate) fn forget_clients() {
    KEPT_CLIENTS.forget();
}

/// Sends a request that only reads, again when it did not get there or the server was busy: a
/// web step ended over one 503. A server that asks for more than 20 seconds is not waited for.
fn send_again(
    req: reqwest::blocking::RequestBuilder,
    more: u32,
) -> Result<reqwest::blocking::Response, reqwest::Error> {
    crate::http::send_passing(req, more, 20, &|| true)
}

fn crawl_client(
    opts: &CrawlOptions,
    timeout: Duration,
) -> Result<reqwest::blocking::Client, String> {
    let allow = opts.allow_private;
    kept_client(Built::Crawl, allow, timeout, || {
        build_crawl_client(allow, timeout)
    })
}

fn build_crawl_client(allow: bool, timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    let mut b = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                attempt.error("리디렉션이 너무 많습니다")
            } else if !allow && literal_ip_blocked(attempt.url()) {
                attempt.error("내부 주소로의 리디렉션을 막았습니다")
            } else {
                attempt.follow()
            }
        }));
    if !allow {
        // A proxy would resolve the name itself, past the public-only resolver.
        b = b.dns_resolver(Arc::new(PublicOnly)).no_proxy();
    }
    b.build().map_err(|e| e.to_string())
}

/// Under a response longer than `HTTP_BODY_MAX`.
pub const HTTP_CUT: &str = "[잘림] 응답이 커서 앞 200KB만 받았습니다.";
/// The most of a response an HTTP step takes.
const HTTP_BODY_MAX: u64 = 200 * 1024;

/// Sends an HTTP node's request and returns `status` + body (text, at most 200 KB).
/// Internal addresses are refused unless `allow_private`; redirects stay on the same
/// origin, so headers carrying a key never follow to another host.
pub fn http_call(
    spec: &crate::exec::HttpSpec,
    allow_private: bool,
    timeout: Duration,
) -> Result<String, String> {
    let url = Url::parse(&spec.url).map_err(|e| format!("주소 오류: {e}"))?;
    if !allow_private && literal_ip_blocked(&url) {
        return Err(format!(
            "내부 주소라서 막았습니다: {} (설정에서 내부망 허용을 켜면 됩니다)",
            url.host_str().unwrap_or("")
        ));
    }
    let client = kept_client(Built::Http, allow_private, timeout, || {
        let mut b = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                let same_origin = attempt
                    .previous()
                    .first()
                    .is_some_and(|first| first.origin() == attempt.url().origin());
                if same_origin && attempt.previous().len() < 5 {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }));
        if !allow_private {
            b = b.dns_resolver(Arc::new(PublicOnly)).no_proxy();
        }
        b.build().map_err(|e| e.to_string())
    })?;
    let method = reqwest::Method::from_bytes(spec.method.as_bytes()).map_err(|e| e.to_string())?;
    // Sent again only when it reads: a POST that failed may have been taken.
    let more = if method.is_safe() { 2 } else { 0 };
    let mut req = client.request(method, url);
    for (k, v) in &spec.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if !spec.body.is_empty() {
        let looks_json = spec.body.starts_with(['{', '[']);
        if looks_json
            && !spec
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            req = req.header(reqwest::header::CONTENT_TYPE, "application/json");
        }
        req = req.body(spec.body.clone());
    }
    let resp = send_again(req, more).map_err(|e| {
        if e.is_timeout() {
            "시간 초과".to_string()
        } else {
            // Not `e.to_string()`: it carries the whole address, `{{env:…}}` tokens included.
            crate::http::why(&e)
        }
    })?;
    let status = resp.status();
    let ctype = content_type(&resp);
    use std::io::Read as _;
    let mut raw = Vec::new();
    resp.take(HTTP_BODY_MAX + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("응답 읽기 실패: {}", crate::http::why_read(&e)))?;
    let cut = raw.len() as u64 > HTTP_BODY_MAX;
    raw.truncate(HTTP_BODY_MAX as usize);
    // The cut can land inside a character, and some servers send legacy encodings.
    let mut body = decode_body(&raw, &ctype);
    if cut {
        // Passed on without a word, half a list was read as all of it (12-22, R15).
        body = format!("{}\n\n{HTTP_CUT}", body.trim_end_matches('\u{FFFD}'));
    }
    if status.is_success() {
        Ok(body)
    } else {
        Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            body.chars().take(500).collect::<String>()
        ))
    }
}

/// robots.txt rules for `User-agent: *` (Disallow / Allow prefixes; longest match wins).
#[derive(Clone, Debug, Default)]
pub struct Robots {
    rules: Vec<(String, bool)>,
}

/// How long a site's robots.txt is kept for page reads.
const ROBOTS_KEPT: Duration = Duration::from_secs(3600);

/// robots.txt rules kept per site: an AI request reads up to eight pages, most of them
/// on a few sites, and asked each site again for every page.
static ROBOTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Robots)>>,
> = std::sync::LazyLock::new(Default::default);

impl Robots {
    /// `fetch`, kept for an hour per site. A site that did not answer is asked again next
    /// time (its "allow nothing" is not kept).
    pub fn fetch_kept(client: &reqwest::blocking::Client, origin: &str) -> Self {
        if let Ok(kept) = ROBOTS.lock()
            && let Some((at, rules)) = kept.get(origin)
            && at.elapsed() < ROBOTS_KEPT
        {
            return rules.clone();
        }
        let rules = Self::fetch(client, origin);
        if rules.rules != Self::nothing().rules
            && let Ok(mut kept) = ROBOTS.lock()
        {
            if kept.len() > 500 {
                kept.retain(|_, (at, _)| at.elapsed() < ROBOTS_KEPT);
            }
            kept.insert(
                origin.to_string(),
                (std::time::Instant::now(), rules.clone()),
            );
        }
        rules
    }
}

impl Robots {
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();
        let mut applies = false;
        let mut in_group_header = false;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if !in_group_header {
                        applies = false;
                    }
                    in_group_header = true;
                    if v == "*" {
                        applies = true;
                    }
                }
                "disallow" | "allow" => {
                    in_group_header = false;
                    if applies && !v.is_empty() {
                        rules.push((v.to_string(), k == "allow"));
                    }
                }
                _ => in_group_header = false,
            }
        }
        Self { rules }
    }

    /// The rules of `origin`, as RFC 9309 reads an answer: a page of rules is them, "not
    /// there" (4xx) allows everything, and a server error or no answer at all allows nothing
    /// (it was taken as "allow everything").
    pub fn fetch(client: &reqwest::blocking::Client, origin: &str) -> Self {
        let resp = match send_again(client.get(format!("{origin}/robots.txt")), 1) {
            Ok(r) => r,
            Err(_) => return Self::nothing(),
        };
        let status = resp.status();
        if status.is_client_error() {
            return Self::default();
        }
        if !status.is_success() {
            return Self::nothing();
        }
        use std::io::Read as _;
        let mut raw = Vec::new();
        match resp.take(512 * 1024).read_to_end(&mut raw) {
            Ok(_) => Self::parse(&String::from_utf8_lossy(&raw)),
            Err(_) => Self::nothing(),
        }
    }

    fn nothing() -> Self {
        Self {
            rules: vec![("/".to_string(), false)],
        }
    }

    /// `target` is the path with its query. Patterns may hold `*` (any characters) and end in
    /// `$` (the end of the address); the longest matching rule wins, Allow on a tie. Only a
    /// trailing `*` was understood, so `/*.pdf` or `/*?` never matched.
    pub fn allows(&self, target: &str) -> bool {
        self.rules
            .iter()
            .filter(|(p, _)| robots_match(p, target))
            .max_by_key(|(p, allow)| (p.len(), *allow))
            .is_none_or(|(_, allow)| *allow)
    }
}

/// The part of an address robots.txt rules are matched against: the path and the query.
fn robots_target(url: &Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

fn robots_match(pattern: &str, target: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let parts: Vec<&str> = pattern.split('*').collect();
    let Some(mut rest) = target.strip_prefix(parts[0]) else {
        return false;
    };
    for (i, part) in parts.iter().enumerate().skip(1) {
        if anchored && i == parts.len() - 1 {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    !anchored || rest.is_empty()
}

/// Fetches pages starting at `starts`, following same-host links up to `opts.depth` hops.
/// Returns the readable text of each page, or an error when no page could be read.
pub fn crawl(
    starts: &[String],
    opts: CrawlOptions,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let client = crawl_client(&opts, timeout)?;
    let max_pages = opts.max_pages.clamp(1, 30) as usize;
    let mut queue: VecDeque<(Url, u32)> = VecDeque::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut problems: Vec<String> = Vec::new();
    for s in starts {
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        let with_scheme = if s.contains("://") {
            s.to_string()
        } else {
            format!("https://{s}")
        };
        match Url::parse(&with_scheme) {
            Ok(u) if matches!(u.scheme(), "http" | "https") => {
                if seen.insert(strip_fragment(&u)) {
                    queue.push_back((u, 0));
                }
            }
            _ => problems.push(format!("주소가 아닙니다: {s}")),
        }
    }
    if queue.is_empty() {
        return Err(if problems.is_empty() {
            "크롤링할 주소가 없습니다. 한 줄에 하나씩 URL을 적으세요".to_string()
        } else {
            problems.join("\n")
        });
    }
    let mut robots: HashMap<String, Robots> = HashMap::new();
    let mut pages: Vec<String> = Vec::new();
    let mut total = 0usize;
    while let Some((url, hop)) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return Err("취소됨".to_string());
        }
        if pages.len() >= max_pages || total >= TOTAL_TEXT {
            break;
        }
        if !opts.allow_private && literal_ip_blocked(&url) {
            problems.push(format!("내부 주소라서 건너뜀: {url}"));
            continue;
        }
        let origin = url.origin().ascii_serialization();
        let rules = robots
            .entry(origin.clone())
            .or_insert_with(|| Robots::fetch(&client, &origin));
        if !rules.allows(&robots_target(&url)) {
            problems.push(format!("robots.txt가 막은 페이지: {url}"));
            continue;
        }
        let page = match fetch_page(&client, &url) {
            Ok(p) => p,
            Err(e) => {
                problems.push(format!("{url}: {e}"));
                continue;
            }
        };
        // Links are read against where the page landed (a redirect to `/docs/` or to
        // `www.`) or its `<base href>`, not the address asked for. A page that landed on
        // another site is not this site's: kept, its links led the crawl there.
        let (text, title, links, base, landed) = page;
        if !same_site(&landed, &url) {
            problems.push(format!("다른 사이트로 넘어가 건너뜀: {url} → {landed}"));
            continue;
        }
        seen.insert(strip_fragment(&landed));
        let mut body: String = text.chars().take(PAGE_TEXT).collect();
        if text.chars().count() > PAGE_TEXT {
            body.push_str("\n…(이하 생략)");
        }
        total += body.chars().count();
        pages.push(format!(
            "## {}\n{}\n\n{}",
            if title.is_empty() {
                url.as_str()
            } else {
                &title
            },
            url,
            body
        ));
        if hop < opts.depth {
            for link in links {
                if let Ok(next) = base.join(&link)
                    && matches!(next.scheme(), "http" | "https")
                    && same_site(&next, &url)
                    && seen.insert(strip_fragment(&next))
                {
                    queue.push_back((next, hop + 1));
                }
            }
        }
    }
    if pages.is_empty() {
        return Err(if problems.is_empty() {
            "읽은 페이지가 없습니다".to_string()
        } else {
            problems.join("\n")
        });
    }
    let mut out = pages.join("\n\n---\n\n");
    if !problems.is_empty() {
        out.push_str("\n\n[건너뛴 페이지]\n");
        out.push_str(&problems.join("\n"));
    }
    Ok(out)
}

fn strip_fragment(u: &Url) -> String {
    let mut u = u.clone();
    u.set_fragment(None);
    u.to_string()
}

fn content_type(resp: &reqwest::blocking::Response) -> String {
    resp.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// A body as text in the encoding it says it is in: the `Content-Type` charset, else a
/// `<meta charset>` near the top, else UTF-8. Read as UTF-8 always, an EUC-KR page (many
/// older Korean sites) came out as replacement characters and was quoted as a source.
pub fn decode_body(bytes: &[u8], content_type: &str) -> String {
    // A byte order mark says it outright.
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc
            .decode_without_bom_handling(&bytes[bom..])
            .0
            .into_owned();
    }
    // JSON is UTF-8 whatever the header says: old servers send
    // `application/json;charset=ISO-8859-1` with UTF-8 inside, read as "í•œê¸€".
    if content_type.to_ascii_lowercase().contains("json")
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return text.to_string();
    }
    let enc = match charset_of(content_type) {
        Some(label) => encoding_rs::Encoding::for_label(label.as_bytes()),
        None => {
            let head =
                String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
            // A page that says UTF-16 in its own text cannot be UTF-16 (it was read as
            // ASCII to find that): HTML takes it as UTF-8.
            meta_charset(&head)
                .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
                .map(|e| e.output_encoding())
        }
    };
    match enc {
        Some(enc) if enc != encoding_rs::UTF_8 => enc.decode(bytes).0.into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn charset_of(content_type: &str) -> Option<String> {
    let at = content_type.find("charset=")? + "charset=".len();
    let v = content_type[at..]
        .split(';')
        .next()?
        .trim()
        .trim_matches(['"', '\'']);
    (!v.is_empty()).then(|| v.to_string())
}

/// `<meta charset="x">` or `<meta http-equiv="Content-Type" content="…; charset=x">`.
fn meta_charset(lower_head: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = lower_head[from..].find("<meta") {
        let start = from + i;
        let end = start + lower_head[start..].find('>')?;
        let tag = &lower_head[start..end];
        // In the old form `charset=` sits inside the content value and reads with its
        // closing quote.
        if let Some(v) = attr(tag, "charset") {
            return Some(v.trim().trim_matches(['"', '\'']).to_string());
        }
        if let Some(c) = attr(tag, "content").and_then(|c| charset_of(&c)) {
            return Some(c);
        }
        from = end;
    }
    None
}

/// One page: (text, title, links, the address it came from after redirects). HTML and
/// plain text only, at most `PAGE_LIMIT` bytes.
fn fetch_page(
    client: &reqwest::blocking::Client,
    url: &Url,
) -> Result<(String, String, Vec<String>, Url, Url), String> {
    let resp = send_again(client.get(url.clone()), 1).map_err(|e| crate::http::why(&e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let landed = resp.url().clone();
    let ctype = content_type(&resp);
    let is_html = ctype.contains("html") || ctype.is_empty();
    if !is_html && !ctype.starts_with("text/") {
        return Err(format!("텍스트가 아닌 문서({ctype})"));
    }
    let mut bytes = Vec::new();
    resp.take(PAGE_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|e| crate::http::why_read(&e))?;
    let raw = decode_body(&bytes, &ctype);
    if !is_html {
        return Ok((
            raw.trim().to_string(),
            String::new(),
            Vec::new(),
            landed.clone(),
            landed,
        ));
    }
    let (text, links) = html_to_text(&raw);
    // Relative links are relative to `<base href>` when the page has one.
    let base = base_href(&raw)
        .and_then(|b| landed.join(&b).ok())
        .unwrap_or_else(|| landed.clone());
    Ok((text, html_title(&raw), links, base, landed))
}

fn base_href(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<base")?;
    let end = start + lower[start..].find('>')?;
    attr(&html[start..end], "href")
}

/// One site whether or not its address starts with `www.` (a crawl of `example.com`
/// that lands on `www.example.com` follows its links).
fn same_site(a: &Url, b: &Url) -> bool {
    let host = |u: &Url| {
        u.host_str()
            .map(|h| h.trim_start_matches("www.").to_ascii_lowercase())
    };
    host(a).is_some() && host(a) == host(b)
}

/// One public page to quote from: its readable text and, when the page states it, the day it
/// was published. Internal addresses are refused and robots.txt is kept, as in `crawl`.
#[cfg(test)]
pub fn read_page(url: &str, timeout: Duration) -> Result<(String, Option<String>), String> {
    read_page_landed(url, timeout).map(|(text, date, _)| (text, date))
}

/// What an address gave.
enum Body {
    Html(String),
    Plain(String),
    Pdf(Vec<u8>),
}

/// `read_page`, and the address the page was read at after redirects. A redirect to
/// another site keeps that site's robots.txt too: only the first site's was asked, and
/// a short link or an aggregator led past it.
#[cfg_attr(test, allow(dead_code))]
pub fn read_page_landed(
    url: &str,
    timeout: Duration,
) -> Result<(String, Option<String>, String), String> {
    read_page_landed_with(url, timeout, false)
}

/// `read_page_landed`, with intranet pages allowed or not (tests read a local server).
fn read_page_landed_with(
    url: &str,
    timeout: Duration,
    allow_private: bool,
) -> Result<(String, Option<String>, String), String> {
    let (body, landed) = page_raw(url, timeout, allow_private)?;
    let landed = landed.to_string();
    Ok(match body {
        Body::Html(raw) => (html_to_text(&raw).0, page_date(&raw), landed),
        Body::Plain(raw) => (raw.trim().to_string(), None, landed),
        Body::Pdf(bytes) => (
            pdf_words(&crate::pdftext::extract_bytes(&bytes, PDF_TIME)?)?,
            None,
            landed,
        ),
    })
}

/// A page's HTML as it came, for what it says about itself, and where it was read.
pub(crate) fn page_html(
    url: &str,
    timeout: Duration,
    allow_private: bool,
) -> Result<(String, Url), String> {
    match page_raw(url, timeout, allow_private)? {
        (Body::Html(raw) | Body::Plain(raw), landed) => Ok((raw, landed)),
        (Body::Pdf(_), _) => Err("텍스트가 아닌 문서(application/pdf)".to_string()),
    }
}

/// A PDF's text as a source is quoted from it: its lines, which end where the page did, put
/// together again, and its letters checked. A font with no list of its letters comes out as
/// signs that mean nothing.
fn pdf_words(text: &str) -> Result<String, String> {
    let strange = |c: &char| {
        matches!(*c, '\u{fffd}' | '\u{e000}'..='\u{f8ff}') || (c.is_control() && !c.is_whitespace())
    };
    let words = || text.chars().filter(|c| !c.is_whitespace());
    if words().filter(strange).count() * 5 > words().count() {
        return Err("PDF의 글자를 읽지 못했습니다(글꼴에 글자 정보가 없습니다)".to_string());
    }
    let mut out = String::new();
    // Whether the line before went on to the next: a long one that ends no sentence, in a
    // paragraph short enough to be quoted whole.
    let (mut goes_on, mut long) = (false, 0);
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(if goes_on { ' ' } else { '\n' });
        }
        let letters = line.chars().count();
        long = if goes_on { long + letters } else { letters };
        goes_on = letters >= 25 && long < 500 && !line.ends_with(['.', '!', '?', ':', '。', '”']);
        out.push_str(&line);
    }
    Ok(out)
}

/// The client for one address, which is one of the open web unless `allow_private`.
fn one_page(
    url: &Url,
    timeout: Duration,
    allow_private: bool,
) -> Result<reqwest::blocking::Client, String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("주소가 아닙니다: {url}"));
    }
    if !allow_private && literal_ip_blocked(url) {
        return Err(format!("내부 주소라서 건너뜀: {url}"));
    }
    let opts = CrawlOptions {
        depth: 0,
        max_pages: 1,
        allow_private,
    };
    crawl_client(&opts, timeout)
}

/// What a site hands out in one small piece (a picture, some JSON), and its type. One larger
/// than `most` is an error.
pub(crate) fn small_file(
    url: &Url,
    most: u64,
    timeout: Duration,
    allow_private: bool,
) -> Result<(Vec<u8>, String), String> {
    let client = one_page(url, timeout, allow_private)?;
    let resp = send_again(client.get(url.clone()), 1).map_err(|e| crate::http::why(&e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let ctype = content_type(&resp);
    let mut bytes = Vec::new();
    resp.take(most + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| crate::http::why_read(&e))?;
    if bytes.len() as u64 > most {
        return Err("파일이 너무 큽니다".to_string());
    }
    Ok((bytes, ctype))
}

/// Why a file was not saved.
#[derive(Debug, PartialEq)]
pub(crate) enum NotSaved {
    /// Nobody wants it any more.
    Stopped,
    TooLarge,
    Failed(String),
}

/// Saves a file of the web at `to`: how large it is, and its type. `going` hears how much is
/// there so far, and says whether to go on.
pub(crate) fn save_file(
    url: &Url,
    to: &std::path::Path,
    most: u64,
    allow_private: bool,
    going: &dyn Fn(u64) -> bool,
) -> Result<(u64, String), NotSaved> {
    use std::io::Write as _;
    let client = one_page(url, FILE_TIME, allow_private).map_err(NotSaved::Failed)?;
    let rules = Robots::fetch_kept(&client, &url.origin().ascii_serialization());
    if !rules.allows(&robots_target(url)) {
        return Err(NotSaved::Failed(format!("robots.txt가 막은 페이지: {url}")));
    }
    let mut resp = send_again(client.get(url.clone()), 1)
        .map_err(|e| NotSaved::Failed(crate::http::why(&e)))?;
    if !resp.status().is_success() {
        return Err(NotSaved::Failed(format!("HTTP {}", resp.status().as_u16())));
    }
    if resp.content_length().is_some_and(|n| n > most) {
        return Err(NotSaved::TooLarge);
    }
    let ctype = content_type(&resp);
    let failed = |e: std::io::Error| NotSaved::Failed(crate::http::why_read(&e));
    let mut file = std::fs::File::create(to).map_err(failed)?;
    let mut piece = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        if !going(size) {
            return Err(NotSaved::Stopped);
        }
        let n = resp.read(&mut piece).map_err(failed)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > most {
            return Err(NotSaved::TooLarge);
        }
        file.write_all(&piece[..n]).map_err(failed)?;
    }
    if size == 0 {
        return Err(NotSaved::Failed("0 bytes".to_string()));
    }
    Ok((size, ctype))
}

/// The most time a file's server may say nothing: each read of it waits so long, however long
/// all of it takes. A cancel is seen between two of them, and it was half an hour (12-27, D5).
const FILE_TIME: Duration = Duration::from_secs(60);

/// What is at an address, and where it was read. Keeps to robots.txt.
fn page_raw(url: &str, timeout: Duration, allow_private: bool) -> Result<(Body, Url), String> {
    let url = Url::parse(url.trim()).map_err(|e| e.to_string())?;
    let client = one_page(&url, timeout, allow_private)?;
    let origin = url.origin().ascii_serialization();
    let rules = Robots::fetch_kept(&client, &origin);
    if !rules.allows(&robots_target(&url)) {
        return Err(format!("robots.txt가 막은 페이지: {url}"));
    }
    let resp = send_again(client.get(url.clone()), 1).map_err(|e| crate::http::why(&e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let landed = resp.url().clone();
    if landed.origin() != url.origin() {
        let there = Robots::fetch_kept(&client, &landed.origin().ascii_serialization());
        if !there.allows(&robots_target(&landed)) {
            return Err(format!("robots.txt가 막은 페이지: {landed}"));
        }
    }
    let ctype = content_type(&resp);
    let is_html = ctype.contains("html") || ctype.is_empty();
    let long = resp.content_length();
    let mut resp = resp;
    let mut bytes = Vec::new();
    let mut more = |bytes: &mut Vec<u8>, most: u64| {
        (resp.by_ref().take(most).read_to_end(bytes)).map_err(|e| crate::http::why_read(&e))
    };
    // By how it starts: servers also send PDFs as a download with no type of its own.
    more(&mut bytes, 1024)?;
    if bytes.windows(5).any(|w| w == b"%PDF-") && !ctype.contains("html") {
        if long.is_none_or(|n| n <= PDF_LIMIT) {
            more(&mut bytes, PDF_LIMIT)?;
        }
        if long.is_some_and(|n| n > PDF_LIMIT) || bytes.len() as u64 > PDF_LIMIT {
            let most = PDF_LIMIT / 1024 / 1024;
            return Err(format!("PDF가 {most}MB보다 큽니다"));
        }
        return Ok((Body::Pdf(bytes), landed));
    }
    if !is_html && !ctype.starts_with("text/") {
        return Err(format!("텍스트가 아닌 문서({ctype})"));
    }
    more(&mut bytes, PAGE_LIMIT - 1024)?;
    let raw = decode_body(&bytes, &ctype);
    let body = if is_html {
        Body::Html(raw)
    } else {
        Body::Plain(raw)
    };
    Ok((body, landed))
}

/// The publication day a page states (`article:published_time`, JSON-LD `datePublished`,
/// a `<time datetime>`), as `YYYY-MM-DD`.
pub fn page_date(html: &str) -> Option<String> {
    static FORMS: std::sync::LazyLock<Vec<regex::Regex>> = std::sync::LazyLock::new(|| {
        [
            r#"(?is)<meta[^>]+(?:property|name|itemprop)\s*=\s*["'](?:article:published_time|og:published_time|datePublished|date|pubdate)["'][^>]*content\s*=\s*["'](\d{4}-\d{2}-\d{2})"#,
            r#"(?is)<meta[^>]+content\s*=\s*["'](\d{4}-\d{2}-\d{2})[^"']*["'][^>]*(?:property|name|itemprop)\s*=\s*["'](?:article:published_time|og:published_time|datePublished|date|pubdate)["']"#,
            r#"(?is)"datePublished"\s*:\s*"(\d{4}-\d{2}-\d{2})"#,
            r#"(?is)<time[^>]+datetime\s*=\s*["'](\d{4}-\d{2}-\d{2})"#,
        ]
        .iter()
        .map(|p| regex::Regex::new(p).expect("static regex"))
        .collect()
    });
    FORMS
        .iter()
        .find_map(|re| re.captures(html).map(|c| c[1].to_string()))
}

pub(crate) fn html_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    lower
        .find("<title")
        .and_then(|s| {
            let open_end = s + lower[s..].find('>')? + 1;
            let close = open_end + lower[open_end..].find("</title>")?;
            Some(decode_entities(html[open_end..close].trim()))
        })
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// Every start tag of `name` in a page, without its brackets.
fn tags<'a>(html: &'a str, lower: &str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open) {
        let start = from + i;
        let Some(len) = lower[start..].find('>') else {
            break;
        };
        from = start + len;
        // `<videos>` is no `<video>`.
        if lower.as_bytes()[start + open.len()].is_ascii_whitespace() {
            out.push(&html[start..from]);
        }
    }
    out
}

/// The `<meta>`s of a page that name something: the name in small letters, and what it says.
pub(crate) fn metas(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    tags(html, &lower, "meta")
        .into_iter()
        .filter_map(|tag| {
            let name = ["property", "name", "itemprop"]
                .iter()
                .find_map(|k| attr(tag, k))?;
            Some((
                name.trim().to_ascii_lowercase(),
                decode_entities(attr(tag, "content")?.trim()),
            ))
        })
        .collect()
}

/// The addresses a page's players load: its own videos first, then what it embeds.
pub(crate) fn sources(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    ["video", "source", "iframe"]
        .iter()
        .flat_map(|name| tags(html, &lower, name))
        .filter_map(|tag| attr(tag, "src").or_else(|| attr(tag, "data-src")))
        .map(|src| decode_entities(&src))
        .collect()
}

/// Value of an attribute in a start tag (double or single quotes).
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[at + name.len()..].trim_start();
        if before_ok && rest.starts_with('=') {
            let eq = tag.len() - rest.len();
            let val = tag[eq + 1..].trim_start();
            let q = val.chars().next()?;
            let v = if q == '"' || q == '\'' {
                let end = val[1..].find(q)?;
                &val[1..1 + end]
            } else {
                val.split(|c: char| c.is_whitespace() || c == '>').next()?
            };
            return Some(v.to_string());
        }
        from = at + name.len();
    }
    None
}

/// Readable text of an HTML document (scripts, styles and page chrome dropped, blocks on
/// their own lines) and the `href`s of its links.
pub fn html_to_text(html: &str) -> (String, Vec<String>) {
    // Not `form`: ASP.NET WebForms pages wrap their whole body in one, and skipping it left
    // them empty. Its option lists (`select`) are what is noise in it.
    const SKIP: [&str; 10] = [
        "script", "style", "noscript", "svg", "nav", "footer", "aside", "select", "iframe", "head",
    ];
    const BLOCK: [&str; 23] = [
        "dt",
        "p",
        "div",
        "br",
        "li",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "tr",
        "section",
        "article",
        "header",
        "main",
        "ul",
        "ol",
        "table",
        "blockquote",
        "pre",
        "hr",
        "dd",
    ];
    let mut out = String::with_capacity(html.len() / 3);
    let mut links = Vec::new();
    let mut skip_until: Option<String> = None;
    let mut i = 0;
    let b = html.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            // Comments.
            if html[i..].starts_with("<!--") {
                i = html[i..].find("-->").map(|e| i + e + 3).unwrap_or(b.len());
                continue;
            }
            let end = match html[i..].find('>') {
                Some(e) => i + e,
                None => break,
            };
            let tag = &html[i + 1..end];
            let closing = tag.starts_with('/');
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            i = end + 1;
            if !closing && matches!(name.as_str(), "script" | "style") {
                // Its text is no HTML: `i<n` in a loop read as a tag that ended after the
                // page's words, and those were gone (12-23, n1). Over it whole.
                let from = i;
                i = html[from..]
                    .match_indices("</")
                    .find(|(e, _)| {
                        html[from + e + 2..]
                            .get(..name.len())
                            .is_some_and(|w| w.eq_ignore_ascii_case(&name))
                    })
                    .map(|(e, _)| from + e)
                    .unwrap_or(b.len());
                skip_until.get_or_insert(name);
                continue;
            }
            if let Some(stop) = &skip_until {
                if closing && &name == stop {
                    skip_until = None;
                    continue;
                }
                // `</head>` may be left out (HTML5, minifiers): the head ends where the body
                // or anything that is not head content starts. Skipping to `</head>` alone
                // returned such a page empty.
                const HEAD_OK: [&str; 8] = [
                    "title", "meta", "link", "style", "script", "base", "noscript", "template",
                ];
                if stop == "head" && !closing && !name.is_empty() {
                    if !HEAD_OK.contains(&name.as_str()) {
                        skip_until = None;
                        if name == "body" {
                            continue;
                        }
                        // Falls through: this tag is the body's first.
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            if !closing && SKIP.contains(&name.as_str()) && !tag.ends_with('/') {
                skip_until = Some(name);
                continue;
            }
            if !closing
                && name == "a"
                && let Some(h) = attr(tag, "href")
            {
                links.push(decode_entities(&h));
            }
            if BLOCK.contains(&name.as_str()) {
                out.push('\n');
            }
            // Cells of a row apart: "서울1,200" read as one number.
            if !closing && matches!(name.as_str(), "td" | "th") && !out.ends_with('\n') {
                out.push_str(" | ");
            }
            continue;
        }
        let next = html[i..].find('<').map(|e| i + e).unwrap_or(b.len());
        if skip_until.is_none() {
            out.push_str(&decode_entities(&html[i..next]));
        }
        i = next;
    }
    let mut text = String::new();
    let mut blank = false;
    for line in out.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank = !text.is_empty();
            continue;
        }
        if blank {
            text.push('\n');
            blank = false;
        }
        text.push_str(&line);
        text.push('\n');
    }
    (text.trim().to_string(), links)
}

pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        // `;` is ASCII, so its byte position is a character boundary.
        let Some(semi) = after.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let ent = &after[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client is built once per kind, setting and time limit, not per call.
    #[test]
    fn clients_are_built_once_per_kind_and_limit() {
        let built = std::cell::Cell::new(0);
        let make = || {
            built.set(built.get() + 1);
            reqwest::blocking::Client::builder()
                .build()
                .map_err(|e| e.to_string())
        };
        let limit = Duration::from_millis(12_345);
        kept_client(Built::Crawl, true, limit, make).unwrap();
        kept_client(Built::Crawl, true, limit, make).unwrap();
        assert_eq!(built.get(), 1, "kept");
        kept_client(Built::Crawl, false, limit, make).unwrap();
        kept_client(Built::Http, true, limit, make).unwrap();
        assert_eq!(built.get(), 3, "another setting or kind is another client");
    }

    /// A dropped connection's error must not carry the address: a token filled in from
    /// `{{env:…}}` would reach the node output, the run record and traces.
    #[test]
    fn a_failed_http_call_does_not_show_the_token_in_its_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in listener.incoming().take(2) {
                drop(s);
            }
        });
        let spec = crate::exec::HttpSpec {
            method: "GET".to_string(),
            url: format!("http://127.0.0.1:{port}/x?token=SECRET-777"),
            headers: vec![],
            body: String::new(),
        };
        let err = http_call(&spec, true, Duration::from_secs(5)).unwrap_err();
        assert!(!err.contains("SECRET-777"), "{err}");
        assert!(
            !crate::llm::without_urls(
                "error sending request for url (https://x.test/?key=AIza-1) caused"
            )
            .contains("AIza-1")
        );
    }

    #[test]
    fn html_text_drops_scripts_and_chrome_and_keeps_links() {
        let html = r#"<html><head><title>T</title><style>.x{}</style></head>
            <body><nav>메뉴</nav><h1>제목 &amp; 부제</h1><p>첫 문단 <a href="/a?x=1&amp;y=2">링크</a></p>
            <script>alert(1)</script><p>둘째&nbsp;문단</p><footer>저작권</footer></body></html>"#;
        let (text, links) = html_to_text(html);
        // Blocks become paragraphs separated by one blank line.
        assert_eq!(text, "제목 & 부제\n\n첫 문단 링크\n\n둘째 문단");
        assert_eq!(links, vec!["/a?x=1&y=2"]);
        assert_eq!(html_title(html), "T");
    }

    #[test]
    fn duckduckgo_results_resolve_redirect_targets() {
        let html = r#"<div class="result"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fdoc&amp;rut=abc">Example <b>Doc</b></a>
            <a class="result__snippet" href="x">Short <b>summary</b> here</a></div>
            <div class="result"><a rel="nofollow" class="result__a" href="https://second.org/">Second</a></div>"#;
        let hits = parse_duckduckgo(html);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].url, "https://example.com/doc");
        assert_eq!(hits[0].title, "Example Doc");
        assert_eq!(hits[0].snippet, "Short summary here");
        assert_eq!(hits[1].url, "https://second.org/");
        assert!(format_hits(&hits).starts_with("[1] Example Doc\nhttps://example.com/doc"));
    }

    #[test]
    fn json_providers_map_their_fields() {
        let brave =
            r#"{"web":{"results":[{"title":"A","url":"https://a.com","description":"d"}]}}"#;
        let hits = parse_json_hits(brave, &["web", "results"], "title", "url", "description");
        assert_eq!(hits[0].url, "https://a.com");
        let serper = r#"{"organic":[{"title":"S","link":"https://s.com","snippet":"x"}]}"#;
        assert_eq!(
            parse_json_hits(serper, &["organic"], "title", "link", "snippet")[0].title,
            "S"
        );
        assert!(parse_json_hits("not json", &["results"], "t", "u", "s").is_empty());
    }

    #[test]
    fn keyed_provider_without_a_key_says_so_before_any_request() {
        // Tests run on many threads: each name here is read by this test only, and the
        // Windows environment calls take a lock, so no other thread sees it half-written.
        unsafe { std::env::remove_var("BRAVE_API_KEY") };
        let err = search(SearchProvider::Brave, None, "q", 5, Duration::from_secs(1)).unwrap_err();
        assert!(err.contains("BRAVE_API_KEY"), "{err}");
    }

    #[test]
    fn embedded_and_reserved_addresses_are_not_public() {
        for ip in [
            "64:ff9b::a9fe:a9fe",
            "::7f00:1",
            "2002:c0a8:0101::1",
            "fec0::1",
            "198.18.0.1",
            "240.0.0.1",
            "192.0.0.8",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public_ip("2002:0808:0808::1".parse().unwrap()));
        assert!(is_public_ip("64:ff9b::808:808".parse().unwrap()));
    }

    #[test]
    fn broken_markup_and_wide_text_do_not_panic() {
        assert_eq!(decode_entities("&amp;한국어 텍스트"), "&한국어 텍스트");
        assert_eq!(decode_entities("&한국어 텍스트"), "&한국어 텍스트");
        let hits =
            parse_duckduckgo("<a class=\"result__a\" href=\"https://x.example\">끝 없는 제목");
        assert!(hits.len() <= 1);
    }

    #[test]
    fn internal_addresses_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip} counted as public");
        }
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(literal_ip_blocked(
            &Url::parse("http://localhost:8080/").unwrap()
        ));
        assert!(literal_ip_blocked(&Url::parse("http://[::1]/").unwrap()));
    }

    /// Live check against the real DuckDuckGo results page (no key). Not in the default run:
    /// The bot-check page DuckDuckGo sends after a burst is an error; a page with no
    /// results and no check is no results.
    #[test]
    fn a_duckduckgo_bot_check_is_an_error() {
        let check = r#"<html><div class="anomaly-modal__title">Unfortunately, bots use DuckDuckGo too.</div></html>"#;
        assert_eq!(duckduckgo_hits(check).unwrap_err(), DDG_BLOCKED);
        assert_eq!(
            duckduckgo_hits("<html><div class=\"no-results\">No results.</div></html>"),
            Ok(vec![])
        );
        let found = r#"<a class="result__a" href="https://x.example/">X</a> anomaly-modal"#;
        assert_eq!(duckduckgo_hits(found).unwrap().len(), 1, "results win");
    }

    /// Searches asked together go one after another, a gap apart; a late one goes at once.
    #[test]
    fn duckduckgo_searches_are_paced() {
        let pace = Pace::new(Duration::from_millis(1500), Duration::from_secs(120));
        let t0 = std::time::Instant::now();
        let waits: Vec<u128> = (0..4).map(|_| pace.book(t0).as_millis()).collect();
        assert_eq!(waits, vec![0, 1500, 3000, 4500]);
        assert_eq!(pace.book(t0 + Duration::from_secs(60)), Duration::ZERO);
        assert_eq!(pace.book(t0 + Duration::from_secs(60)).as_millis(), 1500);
    }

    /// After a block nothing is sent for a while: every search fails at once, then they go
    /// out again.
    #[test]
    fn a_duckduckgo_block_rests_the_searches() {
        let pace = Pace::new(Duration::ZERO, Duration::from_secs(120));
        let t0 = std::time::Instant::now();
        assert!(!pace.resting(t0));
        assert_eq!(pace.wait_turn(), Ok(()));
        pace.blocked(t0);
        assert!(pace.resting(t0 + Duration::from_secs(119)));
        assert!(!pace.resting(t0 + Duration::from_secs(121)));
        assert_eq!(pace.wait_turn().unwrap_err(), DDG_BLOCKED);
        // Turns booked ahead (a second apart): a refusal still books and waits for none.
        let paced = Pace::new(Duration::from_secs(1), Duration::from_secs(120));
        let now = std::time::Instant::now();
        paced.book(now);
        paced.book(now);
        paced.blocked(now);
        let started = std::time::Instant::now();
        assert_eq!(paced.wait_turn().unwrap_err(), DDG_BLOCKED);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "no wait for a refusal"
        );
    }

    /// `cargo test -- --ignored live_web --nocapture`
    #[test]
    #[ignore]
    fn live_web_duckduckgo_and_crawl() {
        let hits = search(
            SearchProvider::DuckDuckGo,
            None,
            "rust egui immediate mode gui",
            5,
            Duration::from_secs(20),
        )
        .expect("search");
        println!("{}", format_hits(&hits));
        assert!(hits.len() >= 3, "parser found {} results", hits.len());
        assert!(hits.iter().all(|h| h.url.starts_with("http")));
        let cancel = AtomicBool::new(false);
        let opts = CrawlOptions {
            depth: 0,
            max_pages: 1,
            allow_private: false,
        };
        let page = crawl(
            &["https://rust-lang.org".to_string()],
            opts,
            Duration::from_secs(20),
            &cancel,
        )
        .expect("crawl");
        println!("{page}");
        // rust-lang.org redirects to www.: the guarded resolver follows it.
        assert!(page.contains("Rust") && page.contains("## "), "{page}");
    }

    /// The resolver itself drops internal answers: a public-looking name that resolves inside
    /// (or rebinds there later) is refused, not only IP literals.
    #[test]
    fn resolver_refuses_names_that_point_inside() {
        use reqwest::dns::Resolve as _;
        use std::str::FromStr as _;
        let mut fut = PublicOnly.resolve(reqwest::dns::Name::from_str("localhost").unwrap());
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(r) => assert!(r.is_err(), "localhost resolved through"),
            std::task::Poll::Pending => panic!("resolver should answer at once"),
        }
    }

    #[test]
    fn robots_rules_follow_longest_match() {
        let r = Robots::parse(
            "User-agent: Googlebot\nDisallow: /\n\nUser-agent: *\nDisallow: /private\nAllow: /private/ok\n",
        );
        assert!(r.allows("/public"));
        assert!(!r.allows("/private/x"));
        assert!(r.allows("/private/ok/page"));
        // Wildcards, the end mark and queries.
        let r = Robots::parse(
            "User-agent: *\nDisallow: /*.pdf$\nDisallow: /*?session=\nDisallow: /tmp*/x\nAllow: /docs/*.pdf$\n",
        );
        assert!(!r.allows("/files/a.pdf"));
        assert!(r.allows("/files/a.pdf.html"), "$ ends the address");
        assert!(r.allows("/docs/a.pdf"), "the longer Allow wins");
        assert!(!r.allows("/page?session=1"));
        assert!(r.allows("/page?lang=ko"));
        assert!(!r.allows("/tmp123/x"));
        assert!(r.allows("/tmp123/y"));
        assert!(!Robots::nothing().allows("/anything"));
        let exact = Robots::parse("User-agent: *\nDisallow: /exact$\n");
        assert!(!exact.allows("/exact"));
        assert!(
            exact.allows("/exact/more"),
            "$ with no wildcard is the whole address"
        );
    }

    /// Local server: two linked pages and a robots.txt. Blocked by default (internal address);
    /// with intranet access on, follows one hop and skips what robots.txt disallows.
    #[test]
    fn crawl_follows_links_respects_robots_and_guards_internal_hosts() {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(12) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (ctype, body) = match path.as_str() {
                    "/robots.txt" => ("text/plain", "User-agent: *\nDisallow: /secret\n".to_string()),
                    "/" => ("text/html", r#"<title>Home</title><p>홈 본문</p><a href="/next">n</a><a href="/secret">s</a><a href="https://other.example/">x</a>"#.to_string()),
                    "/next" => ("text/html", "<title>Next</title><p>둘째 페이지</p>".to_string()),
                    _ => ("text/html", "<p>secret</p>".to_string()),
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let cancel = AtomicBool::new(false);
        let closed = CrawlOptions {
            depth: 1,
            max_pages: 5,
            allow_private: false,
        };
        let err = crawl(
            std::slice::from_ref(&base),
            closed,
            Duration::from_secs(5),
            &cancel,
        )
        .unwrap_err();
        assert!(err.contains("내부 주소"), "{err}");
        let open = CrawlOptions {
            depth: 1,
            max_pages: 5,
            allow_private: true,
        };
        let out = crawl(
            std::slice::from_ref(&base),
            open,
            Duration::from_secs(5),
            &cancel,
        )
        .unwrap();
        assert!(out.contains("## Home") && out.contains("홈 본문"), "{out}");
        assert!(
            out.contains("## Next") && out.contains("둘째 페이지"),
            "{out}"
        );
        assert!(!out.contains("\nsecret"), "robots.txt ignored: {out}");
        assert!(out.contains("robots.txt가 막은 페이지"), "{out}");
        assert!(!out.contains("other.example/\n"), "left the site: {out}");
    }

    /// Serves `answer(path)` -> (status line, extra headers, body) on a local port, for a
    /// fixed number of requests.
    fn local_site(
        requests: usize,
        answer: impl Fn(&str) -> (&'static str, String, String) + Send + 'static,
    ) -> String {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, headers, body) = answer(&path);
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\ncontent-type: text/html\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        base
    }

    /// 2026-12-01 A16: a page read for an AI answer that redirects to another site keeps
    /// that site's robots.txt too (only the first site's was asked), and says where it
    /// landed.
    #[test]
    fn a_redirect_to_another_site_keeps_its_robots_txt() {
        let there = local_site(8, |path| match path {
            "/robots.txt" => (
                "200 OK",
                String::new(),
                "User-agent: *\nDisallow: /secret\n".into(),
            ),
            "/open" => ("200 OK", String::new(), "<p>열린 페이지</p>".into()),
            _ => ("200 OK", String::new(), "<p>막힌 페이지</p>".into()),
        });
        let to = there.clone();
        let here = local_site(8, move |path| match path {
            "/robots.txt" => ("200 OK", String::new(), "User-agent: *\n".into()),
            "/go-secret" => (
                "302 Found",
                format!("location: {to}/secret\r\n"),
                String::new(),
            ),
            _ => (
                "302 Found",
                format!("location: {to}/open\r\n"),
                String::new(),
            ),
        });
        let t = Duration::from_secs(5);
        let err = read_page_landed_with(&format!("{here}/go-secret"), t, true).unwrap_err();
        assert!(
            err.contains("robots.txt가 막은 페이지") && err.contains(&format!("{there}/secret")),
            "{err}"
        );
        let (text, _, landed) = read_page_landed_with(&format!("{here}/go-open"), t, true).unwrap();
        assert!(text.contains("열린 페이지"), "{text}");
        assert_eq!(landed, format!("{there}/open"));
        // Without intranet access, the local address is refused before any request.
        let shut = read_page_landed(&format!("{here}/go-open"), t).unwrap_err();
        assert!(shut.contains("내부 주소"), "{shut}");
    }

    /// A server that sends bytes: `answer` says the type and the body of each path.
    fn local_files(
        requests: usize,
        answer: impl Fn(&str) -> (&'static str, Vec<u8>) + Send + 'static,
    ) -> String {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (ctype, body) = answer(&path);
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    /// 2026-12-31: a PDF found on the web is read as a source, also when it comes as a
    /// download; a damaged one, a file of another kind and a PDF behind robots.txt are not,
    /// and one too large is not even taken in.
    #[test]
    fn a_pdf_on_the_web_is_read_as_a_page() {
        use crate::pdftext::tests::tiny_pdf;
        let site = local_files(20, |path| match path {
            "/robots.txt" => ("text/plain", b"User-agent: *\nDisallow: /shut\n".to_vec()),
            "/report.pdf" | "/shut.pdf" => ("application/pdf", tiny_pdf("ACME sold 4200 units")),
            "/download" => ("application/octet-stream", tiny_pdf("ACME sold 5300 units")),
            "/broken.pdf" => ("application/pdf", b"%PDF-1.7\n1 0 obj << /Type".to_vec()),
            "/large.pdf" => {
                let mut large = tiny_pdf("ACME sold 6400 units");
                large.resize(PDF_LIMIT as usize + 1, b' ');
                ("application/pdf", large)
            }
            "/about" => ("text/html", b"<p>%PDF- is how a PDF starts</p>".to_vec()),
            _ => ("application/zip", vec![7; 5000]),
        });
        let t = Duration::from_secs(10);
        let read = |path: &str| read_page_landed_with(&format!("{site}{path}"), t, true);
        let (text, date, landed) = read("/report.pdf").unwrap();
        assert_eq!((text.as_str(), date), ("ACME sold 4200 units", None));
        assert_eq!(landed, format!("{site}/report.pdf"));
        assert_eq!(read("/download").unwrap().0, "ACME sold 5300 units");
        assert_eq!(read("/about").unwrap().0, "%PDF- is how a PDF starts");
        assert!(read("/broken.pdf").is_err());
        assert!(read("/shut.pdf").unwrap_err().contains("robots.txt"));
        let why = read("/large.pdf").unwrap_err();
        assert!(why.contains("20MB"), "{why}");
        let why = read("/other.zip").unwrap_err();
        assert!(why.contains("텍스트가 아닌 문서(application/zip)"), "{why}");
        // Where a page's own HTML is asked for (a video's page), a PDF is none.
        assert!(page_html(&format!("{site}/report.pdf"), t, true).is_err());
        // Nothing is left behind in the temp folder.
        let mine = format!("symphony-webpdf-{}-", std::process::id());
        let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten();
        let left = left.filter(|f| f.file_name().to_string_lossy().starts_with(&mine));
        assert_eq!(left.count(), 0);
    }

    /// The text of a PDF is put together line by line; signs in place of letters are no text.
    #[test]
    fn the_words_of_a_pdf_are_put_together() {
        // A blank line after every line, as many PDFs come out, ends no paragraph.
        let text = "Sales of the spring season\n\nrose by 12%  in\n\nMarch.\n\n\n2024\n\n14.8\n";
        assert_eq!(
            pdf_words(text).unwrap(),
            "Sales of the spring season rose by 12% in\nMarch.\n2024\n14.8"
        );
        let signs = "\u{e001}\u{e002}\u{e003} ab \u{fffd}\u{fffd}";
        assert!(pdf_words(signs).is_err());
        assert!(pdf_words("매출은 12% 늘었다 \u{fffd}").is_ok());
    }

    /// D3, D5, D6, D9 (2026-11-25): a crawl follows a redirect and reads relative links
    /// against where it landed; an EUC-KR page is Korean, not replacement characters; a
    /// page inside one `<form>` keeps its text; table cells stay apart.
    #[test]
    fn crawl_reads_redirects_legacy_encodings_forms_and_tables() {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(12) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                if path == "/docs" {
                    let _ = write!(
                        s,
                        "HTTP/1.1 301 Moved\r\nlocation: /docs/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    );
                    continue;
                }
                let (ctype, body): (&str, Vec<u8>) = match path.as_str() {
                    "/robots.txt" => ("text/plain", b"User-agent: *\n".to_vec()),
                    "/docs/" => (
                        "text/html",
                        br#"<title>Docs</title><form id="form1"><p>WebForms body</p><a href="guide.html">g</a><select><option>noise</option></select></form>"#.to_vec(),
                    ),
                    "/docs/guide.html" => {
                        let html = "<title>안내</title><table><tr><th>도시</th><th>가격</th></tr><tr><td>서울</td><td>1,200</td></tr></table>";
                        ("text/html; charset=euc-kr", encoding_rs::EUC_KR.encode(html).0.into_owned())
                    }
                    _ => ("text/html", b"<p>other</p>".to_vec()),
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(&body);
            }
        });
        let opts = CrawlOptions {
            depth: 1,
            max_pages: 5,
            allow_private: true,
        };
        let out = crawl(
            &[format!("{base}/docs")],
            opts,
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(out.contains("WebForms body"), "form skipped: {out}");
        assert!(!out.contains("noise"), "{out}");
        assert!(
            out.contains("## 안내"),
            "relative link after the redirect: {out}"
        );
        assert!(out.contains("서울 | 1,200"), "cells: {out}");
        assert!(!out.contains('\u{fffd}'), "EUC-KR read as UTF-8: {out}");
    }

    #[test]
    fn a_body_is_read_in_the_encoding_it_names() {
        let euc = encoding_rs::EUC_KR.encode("한글 본문").0.into_owned();
        assert_eq!(decode_body(&euc, "text/html; charset=EUC-KR"), "한글 본문");
        let mut page = br#"<html><head><meta charset="euc-kr"></head><body>"#.to_vec();
        page.extend_from_slice(&euc);
        assert!(decode_body(&page, "text/html").contains("한글 본문"));
        let mut old =
            br#"<meta http-equiv="Content-Type" content="text/html; charset=ks_c_5601-1987">"#
                .to_vec();
        old.extend_from_slice(&euc);
        assert!(decode_body(&old, "").contains("한글 본문"));
        assert_eq!(decode_body("그대로".as_bytes(), "text/plain"), "그대로");
        // W5/W6 (2026-11-25 evening): JSON is UTF-8 whatever its header says, a page's own
        // "utf-16" is UTF-8, and a byte order mark wins.
        let json = r#"{"이름":"한글"}"#.as_bytes();
        assert_eq!(
            decode_body(json, "application/json;charset=ISO-8859-1"),
            r#"{"이름":"한글"}"#
        );
        let mut sixteen = br#"<meta charset="utf-16"><p>"#.to_vec();
        sixteen.extend_from_slice("한글".as_bytes());
        assert!(decode_body(&sixteen, "text/html").contains("한글"));
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice("한글".as_bytes());
        assert_eq!(
            decode_body(&bom, "text/plain; charset=windows-1252"),
            "한글"
        );
        // With nothing named, the mark itself was kept as the text's first character.
        assert_eq!(decode_body(&bom, "text/plain"), "한글");
        let a = Url::parse("https://example.com/a").unwrap();
        let b = Url::parse("https://www.example.com/b").unwrap();
        let c = Url::parse("https://other.com/").unwrap();
        assert!(same_site(&a, &b) && !same_site(&a, &c));
    }
    /// DeepSeek's search answers in `results` with a `summary` written for models.
    #[test]
    fn deepseek_search_results_read_the_summary() {
        let body = r#"{"results":[{"title":"제목","url":"https://a.example/x","snippet":"짧은 글","summary":"모델용 요약","content":""}]}"#;
        let hits = deepseek_hits(body);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].snippet, "모델용 요약");
        assert_eq!(SearchProvider::DeepSeek.key_env(), "DEEPSEEK_API_KEY");
        assert!(SearchProvider::DeepSeek.needs_key());
    }

    /// W4 (2026-11-25 evening): a `<base href>` on another host does not take the crawl
    /// there (here: the same server under another name, so the page would be read).
    #[test]
    fn a_base_href_elsewhere_keeps_the_crawl_home() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(8) {
                let Ok(mut s) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = match path.as_str() {
                    "/robots.txt" => "User-agent: *\n".to_string(),
                    "/start" => format!(
                        r#"<base href="http://localhost:{port}/"><p>home page</p><a href="away.html">a</a>"#
                    ),
                    _ => "<p>AWAY PAGE</p>".to_string(),
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let opts = CrawlOptions {
            depth: 1,
            max_pages: 5,
            allow_private: true,
        };
        let out = crawl(
            &[format!("http://127.0.0.1:{port}/start")],
            opts,
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(out.contains("home page"), "{out}");
        assert!(
            !out.contains("AWAY PAGE"),
            "followed the base to another host: {out}"
        );
    }

    /// `</head>` may be left out: the page's text still comes through, and a script in the
    /// head with tags in its strings stays out.
    #[test]
    fn a_page_without_a_head_end_keeps_its_text() {
        let html = "<html><head><title>T</title><script>var a = \"<div>no</div>\";</script>\
                    <meta charset=utf-8><body><p>Hello there</p><p>Second</p></body></html>";
        let (text, _) = html_to_text(html);
        assert!(
            text.contains("Hello there") && text.contains("Second"),
            "{text:?}"
        );
        assert!(!text.contains("no"), "{text:?}");
        // Without a body tag either.
        let (text, _) = html_to_text("<head><title>T</title><p>Body text</p>");
        assert!(text.contains("Body text"), "{text:?}");
        // A normal head is still skipped whole.
        let (text, _) = html_to_text("<head><title>T</title><style>p{}</style></head><p>B</p>");
        assert_eq!(text.trim(), "B");
    }

    /// 2026-12-22, R15: a response longer than a step takes says that it was cut.
    #[test]
    fn a_long_response_says_it_was_cut() {
        let base = local_site(2, |path| {
            let n = if path == "/long" {
                300 * 1024
            } else {
                200 * 1024
            };
            ("200 OK", String::new(), "a".repeat(n))
        });
        let ask = |path: &str| {
            let spec = crate::exec::parse_http(&format!("GET {base}{path}")).unwrap();
            http_call(&spec, true, Duration::from_secs(20)).unwrap()
        };
        let long = ask("/long");
        assert!(long.ends_with(HTTP_CUT), "{}", &long[long.len() - 80..]);
        assert!(long.len() < 201 * 1024);
        assert!(!ask("/whole").contains(HTTP_CUT));
    }
}
