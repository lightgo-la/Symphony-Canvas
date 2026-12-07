//! Shared blocking HTTP client cache.
//!
//! Creating a `reqwest::blocking::Client` is expensive due to TLS/connection-pool setup.
//! Don't create one per request; build one per timeout and reuse it.
//! `Client::clone` is cheap because the inside is shared via `Arc`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

type Cache = OnceLock<Mutex<HashMap<u128, reqwest::blocking::Client>>>;

static CLIENTS: Cache = OnceLock::new();
static API_CLIENTS: Cache = OnceLock::new();

/// Returns the shared client for a timeout. Each timeout value is created only once.
pub fn shared_client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    cached(&CLIENTS, timeout, reqwest::blocking::Client::builder())
}

/// Client for LLM API calls, which carry the key in a header. reqwest strips only
/// `Authorization` and cookies when a redirect changes host, so `x-api-key` and
/// `x-goog-api-key` would follow it to the other host. Redirects are followed only
/// within the same origin; any other comes back as the 3xx response.
pub fn api_client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    cached(
        &API_CLIENTS,
        timeout,
        reqwest::blocking::Client::builder().redirect(same_origin_redirects()),
    )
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
    cache: &Cache,
    timeout: Duration,
    builder: reqwest::blocking::ClientBuilder,
) -> Result<reqwest::blocking::Client, String> {
    let key = timeout.as_millis().max(1);
    let slot = cache.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = slot.lock()
        && let Some(hit) = guard.get(&key)
    {
        return Ok(hit.clone());
    }
    let client = builder
        .timeout(timeout)
        .build()
        .map_err(|e| format!("HTTP 준비 실패: {e}"))?;
    if let Ok(mut guard) = slot.lock() {
        guard.insert(key, client.clone());
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_client_per_timeout() {
        let timeout = Duration::from_millis(4321);
        let _a = shared_client(timeout).unwrap();
        let _b = shared_client(timeout).unwrap();
        let guard = CLIENTS.get().unwrap().lock().unwrap();
        assert!(guard.contains_key(&4321));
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
