//! Image and speech audio generation, without an API key.
//!
//! - Images: pollinations.ai (prompt → PNG)
//! - Audio: the speech voices installed in Windows (text → WAV); nothing leaves the PC

use crate::run::JobError;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Kind of media to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Audio,
}

impl MediaKind {
    pub fn ext(&self) -> &'static str {
        match self {
            MediaKind::Image => "png",
            MediaKind::Audio => "wav",
        }
    }
}

/// Minimal URL encoding (keeps alphanumerics and -_.~; everything else becomes %XX).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A Korean voice if any Hangul syllable (U+AC00-U+D7A3) is present, an English one otherwise.
pub fn detect_lang(text: &str) -> &'static str {
    if text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)) {
        "ko"
    } else {
        "en"
    }
}

/// Image-generation URL.
pub fn image_url(prompt: &str, seed: u32) -> String {
    format!(
        "https://image.pollinations.ai/prompt/{}?width=1024&height=1024&nologo=true&seed={seed}",
        url_encode(prompt)
    )
}

/// Which installed voice reads `lang`, by the voices' language tags ("ko-KR"). `None` is the
/// Windows default voice. Only a Korean voice can read Hangul (others skip it without a
/// word), so Korean text without one is an error.
fn pick_voice(langs: &[String], lang: &str) -> Result<Option<usize>, String> {
    if langs.is_empty() {
        return Err(
            "설치된 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요"
                .to_string(),
        );
    }
    let hit = langs.iter().position(|tag| {
        tag.split('-')
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case(lang))
    });
    if hit.is_none() && lang == "ko" {
        return Err(
            "한국어 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요"
                .to_string(),
        );
    }
    Ok(hit)
}

/// Reads `text` out with a voice installed in Windows. The answer is a WAV file's bytes.
#[cfg(windows)]
pub(crate) fn speak(
    text: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    use std::sync::atomic::Ordering;
    use windows::Media::SpeechSynthesis::SpeechSynthesizer;
    use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};

    let failed = |e: windows::core::Error| JobError::Other(format!("음성 합성 실패: {e}"));
    let started = std::time::Instant::now();
    if cancel.load(Ordering::Relaxed) {
        return Err(JobError::Cancelled);
    }
    let voices: Vec<_> = SpeechSynthesizer::AllVoices()
        .map_err(failed)?
        .into_iter()
        .collect();
    let langs: Vec<String> = voices
        .iter()
        .map(|v| v.Language().map(|l| l.to_string()).unwrap_or_default())
        .collect();
    let voice = pick_voice(&langs, detect_lang(text)).map_err(JobError::Other)?;
    let synth = SpeechSynthesizer::new().map_err(failed)?;
    if let Some(i) = voice {
        synth.SetVoice(&voices[i]).map_err(failed)?;
    }
    let job = synth
        .SynthesizeTextToStreamAsync(&text.into())
        .map_err(failed)?;
    // 0 is AsyncStatus::Started. Polled, not joined, so a cancel ends a long text too.
    while job.Status().map_err(failed)?.0 == 0 {
        let stop = if cancel.load(Ordering::Relaxed) {
            JobError::Cancelled
        } else if started.elapsed() >= timeout {
            JobError::Timeout
        } else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let _ = job.Cancel();
        return Err(stop);
    }
    let stream = job.GetResults().map_err(failed)?;
    let size = u32::try_from(stream.Size().map_err(failed)?)
        .map_err(|_| JobError::Other("음성이 너무 깁니다. 글을 나눠 주세요".to_string()))?;
    let read = Buffer::Create(size)
        .and_then(|b| stream.ReadAsync(&b, size, InputStreamOptions::None))
        .and_then(|r| r.join())
        .map_err(failed)?;
    let mut wav = vec![0; read.Length().map_err(failed)? as usize];
    DataReader::FromBuffer(&read)
        .and_then(|r| r.ReadBytes(&mut wav))
        .map_err(failed)?;
    if wav.is_empty() {
        return Err(JobError::Other("빈 응답".to_string()));
    }
    Ok(wav)
}

#[cfg(not(windows))]
pub(crate) fn speak(
    _text: &str,
    _timeout: Duration,
    _cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    Err(JobError::Other(
        "오디오 노드는 Windows에서만 쓸 수 있습니다".to_string(),
    ))
}

/// Fetches bytes from a URL. Empty means an error.
pub fn fetch_bytes(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let bytes = crate::http::shared_client(timeout)?
        .get(url)
        .send()
        .map_err(|e| format!("다운로드 실패: {e}"))?
        .error_for_status()
        .map_err(|e| format!("서버 오류: {e}"))?
        .bytes()
        .map_err(|e| format!("본문 읽기 실패: {e}"))?
        .to_vec();
    if bytes.is_empty() {
        return Err("빈 응답".to_string());
    }
    Ok(bytes)
}

/// Detects the extension from image magic bytes (PNG/JPEG).
pub fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[0..8] == [137, 80, 78, 71, 13, 10, 26, 10] {
        Some("png")
    } else if bytes.len() >= 3 && bytes[0..3] == [255, 216, 255] {
        Some("jpg")
    } else {
        None
    }
}

/// Saves media bytes to the temp folder and returns the path.
fn media_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("prompt_canvas_media")
}

/// Whether a path is a plain file this app generated (inside the media folder, no `..`).
/// Imported files can name any path, and playing one goes through the OS shell.
pub fn is_own_media(path: &str) -> bool {
    let p = std::path::Path::new(path);
    p.starts_with(media_dir())
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// UNC/network paths (`\\host\share`, `//host/share`). Reading one makes Windows
/// authenticate to that host, so imported documents must not point at them.
pub fn is_network_path(path: &str) -> bool {
    path.starts_with("\\\\") || path.starts_with("//")
}

pub fn save_media(stem: &str, ext: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    let dir = media_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("폴더 만들기 실패: {e}"))?;
    let path = dir.join(format!("{stem}.{ext}"));
    std::fs::write(&path, bytes).map_err(|e| format!("파일 쓰기 실패: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_keeps_safe_chars() {
        assert_eq!(url_encode("abc-_.~"), "abc-_.~");
        assert_eq!(url_encode("a b"), "a%20b");
        assert!(url_encode("가").starts_with('%'));
    }

    #[test]
    fn lang_detects_korean() {
        assert_eq!(detect_lang("안녕 world"), "ko");
        assert_eq!(detect_lang("hello"), "en");
        assert_eq!(detect_lang("123"), "en");
    }

    #[test]
    fn the_voice_matches_the_text_language() {
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let both = tags(&["en-US", "ko-KR"]);
        assert_eq!(pick_voice(&both, "ko"), Ok(Some(1)));
        assert_eq!(pick_voice(&both, "en"), Ok(Some(0)));
        // English falls back to the default voice; Hangul has no voice to fall back to.
        assert_eq!(pick_voice(&tags(&["ko-KR"]), "en"), Ok(None));
        assert!(pick_voice(&tags(&["en-US"]), "ko").is_err());
        // "kok" (Konkani) is not Korean.
        assert!(pick_voice(&tags(&["kok-IN"]), "ko").is_err());
        assert!(pick_voice(&[], "en").is_err());
    }

    /// Real speech with the voices of this PC (no network).
    /// cargo test -- --ignored live_speech
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_speech() {
        let go = AtomicBool::new(false);
        let wait = Duration::from_secs(60);
        for text in ["hello world", "안녕하세요. 오늘 회의를 시작하겠습니다."] {
            let wav = speak(text, wait, &go).unwrap_or_else(|e| panic!("{text}: {e:?}"));
            assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
            // Real sound, not a header with silence.
            assert!(wav.len() > 10_000, "{}", wav.len());
            assert!(wav[44..].iter().any(|b| *b != 0));
            println!("{text}: {} bytes", wav.len());
        }
        // A long text stops at its time limit.
        let long = "긴 글을 소리 내어 읽습니다. ".repeat(20_000);
        let got = speak(&long, Duration::from_millis(1), &go);
        assert!(
            matches!(got, Err(JobError::Timeout)),
            "{:?}",
            got.map(|w| w.len())
        );
    }

    /// Real-download smoke test. Requires network access.
    /// cargo test -- --ignored live_media_download
    #[test]
    #[ignore]
    fn live_media_download() {
        let img = fetch_bytes(
            &image_url("a red apple on a table", 7),
            Duration::from_secs(180),
        )
        .expect("이미지 다운로드 실패");
        assert!(
            img.len() > 10_000,
            "이미지가 너무 작다: {}바이트",
            img.len()
        );
        let ext = sniff_image_ext(&img).expect("이미지 형식을 알 수 없음");
        println!("live image: {}바이트 {ext}", img.len());
    }

    #[test]
    fn sniff_tells_png_from_jpeg() {
        assert_eq!(
            sniff_image_ext(&[137, 80, 78, 71, 13, 10, 26, 10, 0]),
            Some("png")
        );
        assert_eq!(sniff_image_ext(&[255, 216, 255, 224]), Some("jpg"));
        assert_eq!(sniff_image_ext(&[0, 1, 2]), None);
        assert_eq!(sniff_image_ext(&[]), None);
    }

    #[test]
    fn urls_contain_params() {
        let u = image_url("cat", 7);
        assert!(u.contains("prompt/cat"));
        assert!(u.contains("seed=7"));
    }
}
