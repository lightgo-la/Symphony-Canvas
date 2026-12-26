//! Output sharing: mail, SNS, text, documents.
//!
//! Channels without text-link sharing (Instagram, etc.)
//! copy the caption to the clipboard, then open the site.

/// Percent-encodes a UTF-8 string.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Truncates by chars (avoids breaking emoji/Hangul).
pub fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}

/// Truncates by encoded length, whole characters only. Cutting at a %XX boundary alone could
/// still split one Hangul char (`%EA%B0%80`) and leave the mail app a broken byte sequence.
fn truncate_encoded(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        let enc = percent_encode(ch.encode_utf8(&mut buf));
        if out.len() + enc.len() > limit {
            break;
        }
        out.push_str(&enc);
    }
    out
}

/// About how many characters of Korean text survive the mail and Threads caps below
/// (1,800 encoded bytes for a mail body): past it the share says that the text is cut.
pub const SHARE_HINT_CHARS: usize = 200;

/// mailto link that opens the mail app. Truncates by post-encoding length.
/// Hangul grows up to 9x when encoded, so truncating by pre-encoding
/// char count would far exceed the mail app limit.
pub fn mailto_url(subject: &str, body: &str) -> String {
    format!(
        "mailto:?subject={}&body={}",
        truncate_encoded(subject, 500),
        truncate_encoded(body, MAIL_BODY_BYTES)
    )
}

/// Where words for the developer go (Settings → About).
pub const FEEDBACK_MAIL: &str = "lightgo1230@gmail.com";

/// `mailto_url` to the developer.
pub fn feedback_mailto(subject: &str, body: &str) -> String {
    mailto_url(subject, body).replacen("mailto:", &format!("mailto:{FEEDBACK_MAIL}"), 1)
}

/// The same mail in Gmail's own page, for a PC with no mail program.
pub fn feedback_gmail(subject: &str, body: &str) -> String {
    format!(
        "https://mail.google.com/mail/?view=cm&fs=1&to={}&su={}&body={}",
        percent_encode(FEEDBACK_MAIL),
        truncate_encoded(subject, 100),
        truncate_encoded(body, MAIL_BODY_BYTES)
    )
}

/// Encoded bytes of a mail body a mail link keeps.
pub const MAIL_BODY_BYTES: usize = 1800;

/// Facebook has no text prefill, so this opens home.
/// The caption is copied to the clipboard first (same flow as Instagram).
pub fn facebook_url() -> &'static str {
    "https://www.facebook.com/"
}

/// The longest link a share button opens. Windows hands a link to the browser through the
/// shell (`ShellExecute`), whose URL limit is about 2,048 characters
/// (`INTERNET_MAX_URL_LENGTH` is 2,083): links of 4,000 may not open at all.
pub const MAX_LINK: usize = 2000;

/// `base` with as much of `text`, percent-encoded and in whole characters, as keeps the
/// link within `MAX_LINK`.
fn capped_link(base: &str, text: &str) -> String {
    format!(
        "{base}{}",
        truncate_encoded(text, MAX_LINK.saturating_sub(base.len()))
    )
}

/// Threads post-intent URL. Capped by encoded length too: 1500 Hangul chars encode to
/// ~13,500 bytes, past what browsers and the share endpoint take in a URL.
pub fn threads_url(text: &str) -> String {
    capped_link(
        "https://www.threads.com/intent/post?text=",
        &truncate_chars(text, 1500),
    )
}

/// The most an X post without a subscription holds, as X counts it.
const X_POST: usize = 280;

/// What X counts a character as: one for Latin, Cyrillic, Arabic and the like and for
/// common punctuation, two for the rest (Hangul, Han, kana, emoji).
fn x_weight(c: char) -> usize {
    match c as u32 {
        0..=4351 | 8192..=8205 | 8208..=8223 | 8242..=8247 => 1,
        _ => 2,
    }
}

/// `text` as one X post: whole when it fits, else its start and "…".
fn x_post(text: &str) -> String {
    if text.chars().map(x_weight).sum::<usize>() <= X_POST {
        return text.to_string();
    }
    let mut left = X_POST - x_weight('…');
    let mut out: String = text
        .chars()
        .take_while(|c| {
            let fits = x_weight(*c) <= left;
            left = left.saturating_sub(x_weight(*c));
            fits
        })
        .collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// X's post composer with the text in it. A post of Thai or Devanagari text (one each to X,
/// nine bytes encoded) is longer than a link takes: it is cut to `MAX_LINK` as well.
pub fn x_url(text: &str) -> String {
    capped_link("https://x.com/intent/tweet?text=", &x_post(text))
}

/// LinkedIn's post composer with the start of the text in it. Not a documented link, so the
/// text is on the clipboard as well.
pub fn linkedin_url(text: &str) -> String {
    capped_link(
        "https://www.linkedin.com/feed/?shareActive=true&text=",
        &truncate_chars(text, 3000),
    )
}

/// WhatsApp's documented link (wa.me): the text in it, the chat picked there.
pub fn whatsapp_url(text: &str) -> String {
    capped_link("https://wa.me/?text=", text)
}

/// Telegram's share link: the text in it, the chat picked there. The text goes in `url`: a
/// link whose `url` is empty, or starts with "@", opens nothing in the app.
pub fn telegram_url(text: &str) -> String {
    capped_link(
        "https://t.me/share/url?url=",
        text.trim_start_matches(|c: char| c == '@' || c.is_whitespace()),
    )
}

/// Discord has no link that takes a text, so this opens the direct messages.
pub fn discord_url() -> &'static str {
    "https://discord.com/channels/@me"
}

/// Instagram has no text prefill, so this opens home.
pub fn instagram_url() -> &'static str {
    "https://www.instagram.com/"
}

/// Builds markdown for saving a document. Title newlines would break
/// document structure, so they are flattened to spaces.
/// How a node's last run ended, in a word a spreadsheet can filter on.
pub fn status_word(output: &str) -> &'static str {
    use crate::cards::Outcome;
    match crate::cards::outcome(crate::i18n::Lang::En, output) {
        Outcome::None => "empty",
        Outcome::Done => "done",
        Outcome::Error => "error",
        Outcome::NotRun("Skipped") => "skipped",
        Outcome::NotRun("Rejected") => "rejected",
        Outcome::NotRun(_) => "cancelled",
    }
}

/// Every node's result as rows (id, title, status, model, tokens, cost, output), as CSV or
/// JSON: a Markdown of 500 "## title" blocks had no status, no id to tell same titles
/// apart, and error text read like answers. `failed_only`: errors and skips alone.
pub fn results_table(nodes: &[crate::node::PromptNode], json: bool, failed_only: bool) -> String {
    let mut rows: Vec<&crate::node::PromptNode> = nodes
        .iter()
        .filter(|n| {
            !failed_only
                || matches!(
                    status_word(&n.output),
                    "error" | "skipped" | "rejected" | "cancelled"
                )
        })
        .collect();
    rows.sort_by_key(|n| n.id);
    if json {
        let list: Vec<serde_json::Value> = rows
            .iter()
            .map(|n| {
                serde_json::json!({
                    "id": n.id,
                    "title": n.title,
                    "status": status_word(&n.output),
                    "model": n.model,
                    "input_tokens": n.last_usage.map(|u| u.prompt()),
                    "output_tokens": n.last_usage.map(|u| u.output),
                    "cost_usd": n.last_cost,
                    "output": n.output,
                })
            })
            .collect();
        return serde_json::to_string_pretty(&list).unwrap_or_default();
    }
    // Quoted, and a text that starts like a formula made text: Excel runs a quoted
    // `"=1+1"` all the same (an output is the model's, or a web page's, words).
    let cell = |s: &str| format!("\"{}\"", crate::filegen::safe_cell(s).replace('"', "\"\""));
    let mut out = String::from(
        "\u{feff}id,title,status,model,input_tokens,output_tokens,cost_usd,output\r\n",
    );
    for n in rows {
        let opt = |v: Option<u64>| v.map_or(String::new(), |v| v.to_string());
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{}\r\n",
            n.id,
            cell(&n.title),
            status_word(&n.output),
            cell(n.model.as_deref().unwrap_or("")),
            opt(n.last_usage.map(|u| u.prompt())),
            opt(n.last_usage.map(|u| u.output)),
            n.last_cost.map_or(String::new(), |c| format!("{c:.6}")),
            cell(&n.output),
        ));
    }
    out
}

pub fn to_markdown(title: &str, body: &str) -> String {
    let title = title.replace(['\r', '\n'], " ");
    format!("# {title}\n\n{body}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_korean_and_symbols() {
        assert_eq!(percent_encode("가 나"), "%EA%B0%80%20%EB%82%98");
        assert_eq!(percent_encode("abc-_.~"), "abc-_.~");
    }

    #[test]
    fn truncates_by_chars_not_bytes() {
        assert_eq!(truncate_chars("가나다라", 2), "가나");
        assert_eq!(truncate_chars("abc", 10), "abc");
    }

    #[test]
    fn an_x_post_fits_what_x_allows() {
        let weigh = |s: &str| s.chars().map(x_weight).sum::<usize>();
        assert_eq!(x_post("짧은 글"), "짧은 글");
        assert_eq!(x_post(&"a".repeat(280)), "a".repeat(280));
        // 140 Hangul syllables fill a post.
        assert_eq!(x_post(&"가".repeat(140)), "가".repeat(140));
        for text in ["가".repeat(141), "a".repeat(281), "가 나\n😀b ".repeat(90)] {
            let post = x_post(&text);
            assert!(
                post.ends_with('…') && weigh(&post) <= 280,
                "{}",
                weigh(&post)
            );
            assert!(weigh(&post) >= 274, "cut too early: {}", weigh(&post));
            assert!(text.starts_with(post.trim_end_matches('…')));
        }
        let url = x_url("a&b=c #가");
        assert_eq!(
            url,
            "https://x.com/intent/tweet?text=a%26b%3Dc%20%23%EA%B0%80"
        );
    }

    #[test]
    fn a_linkedin_link_stays_short_and_whole() {
        assert_eq!(
            linkedin_url("가 b"),
            "https://www.linkedin.com/feed/?shareActive=true&text=%EA%B0%80%20b"
        );
        let long = linkedin_url(&"가".repeat(5000));
        assert!(long.len() <= MAX_LINK, "{}", long.len());
        assert_eq!(
            (long.len() - linkedin_url("").len()) % 9,
            0,
            "half a character"
        );
    }

    /// C11: no share link passes what Windows opens (about 2,048 characters): LinkedIn and
    /// Threads took up to 4,000 encoded bytes, X up to 2,500 for a post in Thai.
    #[test]
    fn every_share_link_opens_on_windows() {
        let texts = [
            "가".repeat(5000),
            "ก".repeat(5000),
            "अ".repeat(5000),
            "😀".repeat(5000),
            "Ж".repeat(5000),
            "a b ".repeat(5000),
        ];
        for text in &texts {
            for (name, url) in [
                ("x", x_url(text)),
                ("linkedin", linkedin_url(text)),
                ("threads", threads_url(text)),
                ("whatsapp", whatsapp_url(text)),
                ("telegram", telegram_url(text)),
            ] {
                assert!(url.len() <= MAX_LINK, "{name}: {}", url.len());
                // Cut at whole characters; a long text still fills most of the room (an X
                // post is shorter anyway).
                assert!(
                    name == "x" || url.len() > MAX_LINK / 2,
                    "{name}: {}",
                    url.len()
                );
                let q = url.rsplit_once('=').unwrap().1;
                assert!(!q.ends_with('%') && q.as_bytes()[q.len().saturating_sub(2)] != b'%');
            }
        }
    }

    #[test]
    fn messenger_links_carry_the_text() {
        assert_eq!(
            whatsapp_url("가 &b"),
            "https://wa.me/?text=%EA%B0%80%20%26b"
        );
        assert_eq!(
            telegram_url(" @모두 a"),
            "https://t.me/share/url?url=%EB%AA%A8%EB%91%90%20a"
        );
        assert!(discord_url().starts_with("https://discord.com/"));
    }

    #[test]
    fn mailto_has_subject_and_body() {
        let url = mailto_url("제목", "본문");
        assert!(url.starts_with("mailto:?subject="));
        assert!(url.contains("&body="));
        assert!(!url.contains(' '));
    }

    #[test]
    fn sns_urls_are_https() {
        assert!(facebook_url().starts_with("https://"));
        assert!(threads_url("hi").starts_with("https://"));
        let long = threads_url(&"가".repeat(1500));
        let q = long.split_once("text=").unwrap().1;
        assert!(
            long.len() <= MAX_LINK && q.len().is_multiple_of(9),
            "{}",
            long.len()
        );
        assert!(instagram_url().starts_with("https://"));
    }

    #[test]
    fn mailto_stays_within_encoded_limit() {
        // 1000 Hangul chars exceed 9000 chars when encoded. Must be truncated.
        let long = "가".repeat(1000);
        let url = mailto_url("제", &long);
        let body = url.split("&body=").nth(1).unwrap();
        assert!(body.len() <= 1800);
        // The cut end must not be mid-%XX.
        assert!(!body.ends_with('%'));
        assert!(
            body.len() < 2
                || body.as_bytes()[body.len() - 2] != b'%'
                || body.len() >= 3 && body.as_bytes()[body.len() - 3] == b'%'
        );
    }

    /// The cut never lands inside one character's escapes: the body decodes to valid UTF-8.
    #[test]
    fn mailto_cut_keeps_whole_characters() {
        let text = format!("a{}", "가".repeat(1000));
        let url = mailto_url("제", &text);
        let body = url.split("&body=").nth(1).unwrap();
        assert!(body.len() <= 1800);
        let mut bytes = Vec::new();
        let raw = body.as_bytes();
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'%' {
                let hex = std::str::from_utf8(&raw[i + 1..i + 3]).unwrap();
                bytes.push(u8::from_str_radix(hex, 16).unwrap());
                i += 3;
            } else {
                bytes.push(raw[i]);
                i += 1;
            }
        }
        let decoded = String::from_utf8(bytes).expect("cut split a character");
        assert!(decoded.starts_with("a가"));
    }

    #[test]
    fn markdown_has_title_first() {
        let md = to_markdown("T", "B");
        assert!(md.starts_with("# T\n\nB"));
    }

    #[test]
    fn markdown_flattens_title_newlines() {
        let md = to_markdown("A\nB", "C");
        assert!(md.starts_with("# A B\n\nC"));
    }

    /// Repro 2026-12-12 R11: an output that starts like a formula was written as a quoted
    /// cell, which Excel still runs.
    #[test]
    fn repro_1212_11_results_csv_guards_formulas() {
        let mut n = crate::node::PromptNode::new(
            1,
            "=HYPERLINK(\"x\")".to_string(),
            "x".to_string(),
            true,
            [0.0, 0.0],
        );
        n.output = "=1+1".to_string();
        n.model = Some("@m".to_string());
        let csv = results_table(&[n], false, false);
        let line = csv.lines().nth(1).unwrap_or_default().to_string();
        assert!(
            !line.contains("\"=1+1\""),
            "an output starting with '=' is written as a live formula cell: {line}"
        );
        assert!(line.contains("\"'=1+1\""), "{line}");
        assert!(line.contains("\"'=HYPERLINK(\"\"x\"\")\""), "{line}");
        assert!(line.contains("\"'@m\""), "{line}");
    }

    /// Results as a table: a status per row, quotes kept inside cells, failures alone.
    #[test]
    fn results_table_has_status_and_escapes() {
        let mk = |id: usize, title: &str, out: &str| {
            let mut n = crate::node::PromptNode::new(
                id,
                title.to_string(),
                "p".to_string(),
                true,
                [0.0, 0.0],
            );
            n.output = out.to_string();
            n
        };
        let nodes = vec![
            mk(2, "둘", "[오류] 시간 초과"),
            mk(1, "하나 \"따옴\"", "답, 쉼표\n두 줄"),
            mk(3, "셋", "[건너뜀] 앞 노드 실패"),
        ];
        let csv = results_table(&nodes, false, false);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert!(
            lines[0]
                .trim_start_matches('\u{feff}')
                .starts_with("id,title,status")
        );
        assert!(
            lines[1].starts_with("1,\"하나 \"\"따옴\"\"\",done,"),
            "{}",
            lines[1]
        );
        assert!(csv.contains("\"답, 쉼표\n두 줄\""));
        assert!(lines[2].starts_with("2,\"둘\",error,"));
        let failed = results_table(&nodes, false, true);
        assert!(!failed.contains("하나") && failed.contains("error") && failed.contains("skipped"));
        let json: serde_json::Value =
            serde_json::from_str(&results_table(&nodes, true, false)).unwrap();
        assert_eq!(json[0]["id"], 1);
        assert_eq!(json[2]["status"], "skipped");
    }
}
