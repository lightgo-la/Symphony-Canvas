//! Shared blocking HTTP clients, and what a failed request says.
//!
//! Creating a `reqwest::blocking::Client` is expensive due to TLS/connection-pool setup, and
//! each has a thread of its own. Don't create one per request; build one per timeout and reuse
//! it. `Client::clone` is cheap because the inside is shared via `Arc`.
//!
//! Only the last few are kept: a recording's time limit depends on its size, so a hundred
//! recordings left a hundred clients and their threads. (One client with a limit per request
//! is no way out: reqwest counts that limit to the end of the body, and a long streamed
//! answer would be cut off by it.)

use std::error::Error;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;

/// Clients of one kind kept at most, the one used last at the end.
const KEPT: usize = 8;

/// Clients kept by what they were built for.
pub(crate) struct Clients<K>(Mutex<Vec<(K, Client)>>);

impl<K: PartialEq> Clients<K> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The client for `key`, made when none is kept.
    pub(crate) fn get(
        &self,
        key: K,
        make: impl FnOnce() -> Result<Client, String>,
    ) -> Result<Client, String> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = kept.iter().position(|(k, _)| *k == key) {
            let hit = kept.remove(at);
            let client = hit.1.clone();
            kept.push(hit);
            return Ok(client);
        }
        let client = make()?;
        if kept.len() >= KEPT {
            // A request still using it has its own handle: only this one is let go of.
            kept.remove(0);
        }
        kept.push((key, client.clone()));
        Ok(client)
    }

    pub(crate) fn forget(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

static CLIENTS: Clients<u128> = Clients::new();
static API_CLIENTS: Clients<u128> = Clients::new();

/// Returns the shared client for a timeout.
pub fn shared_client(timeout: Duration) -> Result<Client, String> {
    cached(&CLIENTS, timeout, Client::builder())
}

/// Client for LLM API calls, which carry the key in a header. reqwest strips only
/// `Authorization` and cookies when a redirect changes host, so `x-api-key` and
/// `x-goog-api-key` would follow it to the other host. Redirects are followed only
/// within the same origin; any other comes back as the 3xx response.
pub fn api_client(timeout: Duration) -> Result<Client, String> {
    cached(
        &API_CLIENTS,
        timeout,
        Client::builder().redirect(same_origin_redirects()),
    )
}

/// Why a request failed, without its address (which can carry a key): reqwest's own words are
/// only "error sending request", and what is behind them (refused, no such name, a
/// certificate) is what a person can act on. A failure to connect also lets go of the kept
/// clients (see `lost_touch`).
pub fn why(e: &reqwest::Error) -> String {
    if e.is_connect() {
        lost_touch(e.url());
    }
    chain(e)
}

/// Sends a request that may be sent twice without harm, and again (at most `more` times) when
/// it did not get there or the server was busy or failing. The last answer is given back
/// whatever it says. `longest`: a server that asks for more seconds is not waited for.
pub(crate) fn send_passing(
    req: reqwest::blocking::RequestBuilder,
    more: u32,
    longest: u64,
    going: &dyn Fn() -> bool,
) -> Result<reqwest::blocking::Response, reqwest::Error> {
    let mut req = req;
    for n in 1.. {
        let next = (n <= more).then(|| req.try_clone()).flatten();
        let sent = req.send();
        let Some(next) = next else {
            return sent;
        };
        let asked = match &sent {
            Ok(r) if crate::retry::passing_status(r.status().as_u16(), "") => {
                crate::llm::retry_after(r.headers())
            }
            // An address the app itself refuses (`web::PublicOnly`) fails as a name that is
            // not found: it will not be found the next time either.
            Err(e) if e.is_connect() && !why(e).contains("내부 주소") => None,
            _ => return sent,
        };
        if asked.is_some_and(|s| s > longest)
            || !crate::retry::wait(crate::retry::wait_before(n, asked), going)
        {
            return sent;
        }
        req = next;
    }
    unreachable!("ends when no try is left")
}

/// `why` for a body that broke off while it was read.
pub fn why_read(e: &std::io::Error) -> String {
    chain(e)
}

/// An error and what caused it, each said once.
fn chain(e: &(dyn Error + 'static)) -> String {
    let mut said = crate::llm::without_urls(&e.to_string()).trim().to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let words = c.to_string();
        let words = crate::llm::without_urls(&words);
        if !words.trim().is_empty() && !said.contains(words.trim()) {
            said.push_str(": ");
            said.push_str(words.trim());
        }
        cause = c.source();
    }
    crate::llm::trim_error(&said)
}

/// A client reads the system's proxy once, when it is made: after a move between the office,
/// home and a VPN every request failed until the app was started again. The next request after
/// a failure to connect makes its client anew. Not for a server on this PC (no proxy is used
/// for it; an Ollama that is not running would throw the clients away at every look), and not
/// more often than every few seconds.
fn lost_touch(url: Option<&reqwest::Url>) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let here = url.and_then(|u| u.host_str()).is_some_and(|h| {
        let h = h.trim_start_matches('[').trim_end_matches(']');
        h == "localhost"
            || h.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if here {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
        return;
    }
    *last = Some(Instant::now());
    CLIENTS.forget();
    API_CLIENTS.forget();
    crate::web::forget_clients();
}

/// Follows a redirect only within the first request's origin (at most 4 hops).
pub fn same_origin_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let same_origin = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if same_origin && attempt.previous().len() < 5 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

fn cached(
    kept: &Clients<u128>,
    timeout: Duration,
    builder: reqwest::blocking::ClientBuilder,
) -> Result<Client, String> {
    kept.get(timeout.as_millis().max(1), || {
        builder
            .timeout(timeout)
            .build()
            .map_err(|e| format!("HTTP 준비 실패: {e}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C12: one client per time limit, and only the last few of them.
    #[test]
    fn a_few_clients_are_kept() {
        let kept: Clients<u64> = Clients::new();
        let made = std::cell::Cell::new(0);
        let get = |key| {
            kept.get(key, || {
                made.set(made.get() + 1);
                Client::builder().build().map_err(|e| e.to_string())
            })
            .unwrap()
        };
        get(0);
        get(0);
        assert_eq!(made.get(), 1);
        for key in 1..20 {
            get(key);
            get(0);
        }
        assert_eq!(made.get(), 20, "one in use stays");
        assert_eq!(kept.0.lock().unwrap().len(), KEPT);
        kept.forget();
        get(0);
        assert_eq!(made.get(), 21);
    }

    /// B2: what is behind a failed request is said, and its address is not.
    #[test]
    fn a_failed_request_says_why() {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1?key=SECRET", gone.local_addr().unwrap());
        drop(gone);
        let e = api_client(Duration::from_secs(5))
            .unwrap()
            .get(&url)
            .send()
            .unwrap_err();
        assert!(e.is_connect());
        let said = why(&e);
        assert!(said.contains("os error"), "{said}");
        assert!(
            !said.contains("SECRET") && !said.contains("http://"),
            "{said}"
        );
    }

    /// A redirect to another origin must not carry the key header there: the API client
    /// stops at the 3xx, and the second server never sees a request.
    #[test]
    fn api_client_does_not_follow_cross_origin_redirects() {
        use std::io::{Read, Write};
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        other.set_nonblocking(true).unwrap();
        let other_url = format!("http://{}/stolen", other.local_addr().unwrap());
        let first = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let first_url = format!("http://{}/v1", first.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut sock, _) = first.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf);
            let reply = format!(
                "HTTP/1.1 307 Temporary Redirect\r\nlocation: {other_url}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            );
            let _ = sock.write_all(reply.as_bytes());
        });
        let resp = api_client(Duration::from_secs(5))
            .unwrap()
            .post(&first_url)
            .header("x-goog-api-key", "SECRET")
            .body("{}")
            .send()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 307);
        assert!(
            other.accept().is_err(),
            "the redirect target received the request (and the key header)"
        );
    }
}
