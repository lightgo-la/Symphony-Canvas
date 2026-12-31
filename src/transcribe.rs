//! "음성 → 텍스트" (Transcribe) nodes: a node's recordings, and the audio of the audio nodes
//! linked into it, become a transcript through the engine the node (or the settings) names:
//! RTZR, Naver CLOVA Speech, OpenAI, Google Gemini, ElevenLabs or Gnani.ai.
//!
//! The recordings are the person's own, so the transcript is treated like a file the
//! person read in (not outside text). Sending them out is an upload, so a canvas nobody on
//! this PC trusted holds the node first (see `PromptNode::needs_trust`).

use crate::llm::Usage;
use crate::run::{JobError, JobResult};
use crate::speech::{self, Gate, Pace, SpeechConfig, SttEngine, Try};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What one engine heard in one recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// The whole text (Gemini's already carries `화자 N:` lines when asked to).
    pub text: String,
    /// Pieces with the engine's own speaker id, when it told speakers apart.
    pub segments: Vec<(Option<String>, String)>,
    pub seconds: Option<f64>,
    /// Tokens (Gemini) and USD (OpenAI) when known.
    pub usage: Option<Usage>,
    pub cost: Option<f64>,
    /// The engine stopped at its output limit.
    pub cut: bool,
    /// The engine stopped for another reason, which it named (Gemini's `OTHER`).
    pub broke: Option<String>,
}

/// What every engine call is given.
pub struct Ctx<'a> {
    pub deadline: Instant,
    pub stop: &'a dyn Fn() -> bool,
    pub progress: &'a dyn Fn(String),
    pub pace: Pace,
    pub diarize: bool,
    /// ISO 639-1 language (`ko`), for the engines that take one.
    pub language: String,
    /// Words the engine should expect (the node's prompt, one per line).
    pub keywords: Vec<String>,
    /// Values never to show in an error.
    pub secrets: Vec<String>,
    /// The UI's language, for the progress lines.
    pub lang: crate::i18n::Lang,
}

impl Ctx<'_> {
    /// A progress word in the UI's language.
    pub(crate) fn word(&self, key: &'static str) -> &'static str {
        crate::i18n::t(self.lang, key)
    }

    pub fn secrets_with(&self, key: &str) -> Vec<String> {
        let mut s = self.secrets.clone();
        if !key.trim().is_empty() {
            s.push(key.trim().to_string());
        }
        s
    }

    fn try_with<'g, 'b>(
        &'b self,
        gate: Option<&'g Gate>,
        secrets: &'b [String],
        last: &'b [&'b str],
    ) -> Try<'g, 'b> {
        Try {
            gate,
            pace: self.pace,
            deadline: self.deadline,
            stop: self.stop,
            secrets,
            final_codes: last,
        }
    }
}

/// `화자 N: …` lines from segments, speakers numbered in the order they first speak, a
/// speaker's consecutive pieces on one line. None when no piece names a speaker.
pub fn speaker_lines(segments: &[(Option<String>, String)]) -> Option<String> {
    if !segments.iter().any(|(s, _)| s.is_some()) {
        return None;
    }
    let mut order: Vec<String> = Vec::new();
    let mut lines: Vec<(usize, String)> = Vec::new();
    for (speaker, text) in segments {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let id = speaker.clone().unwrap_or_default();
        let n = match order.iter().position(|o| *o == id) {
            Some(i) => i + 1,
            None => {
                order.push(id);
                order.len()
            }
        };
        match lines.last_mut() {
            Some((last, t)) if *last == n => {
                t.push(' ');
                t.push_str(text);
            }
            _ => lines.push((n, text.to_string())),
        }
    }
    Some(
        lines
            .into_iter()
            .map(|(n, t)| format!("화자 {n}: {t}"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The transcript of one recording as the node shows it.
pub fn heard_text(h: &Heard, diarize: bool) -> String {
    if diarize && let Some(lines) = speaker_lines(&h.segments) {
        return lines;
    }
    if !h.text.trim().is_empty() {
        return h.text.trim().to_string();
    }
    h.segments
        .iter()
        .map(|(_, t)| t.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// One recording's text, or a section per file name when there are several.
pub fn sections(files: &[(String, String)]) -> String {
    match files {
        [(_, one)] => one.clone(),
        many => many
            .iter()
            .map(|(name, text)| format!("## {name}\n\n{text}"))
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// `ko` of `ko`, `ko-KR`; None for `auto`, `detect` and the like.
pub fn iso639(lang: &str) -> Option<String> {
    let l = lang.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    (l.len() == 2 && l.chars().all(|c| c.is_ascii_alphabetic())).then_some(l)
}

/// The keywords a node's prompt lists: one per line, without what the APIs refuse.
pub fn keywords_of(prompt: &str) -> Vec<String> {
    prompt
        .lines()
        .map(|l| l.replace(['<', '>', '\r'], "").trim().to_string())
        .filter(|l| !l.is_empty())
        .take(200)
        .collect()
}

// ── OpenAI ─────────────────────────────────────────────────────────

const OPENAI_FORMATS: &[&str] = &[
    "flac", "mp3", "mp4", "mpeg", "mpga", "m4a", "ogg", "wav", "webm",
];
pub const OPENAI_MAX_BYTES: u64 = 25 * 1024 * 1024;
const OPENAI_PIECE_BYTES: u64 = 24 * 1024 * 1024;
/// USD a minute of `gpt-transcribe` (2026-12-12).
pub const OPENAI_USD_PER_MIN: f64 = 0.0045;

/// Transcripts of the pieces of a recording whose later piece failed, with what each was
/// billed for: the same node run again asks for the missing ones only. A long recording's
/// last piece failing threw away all that was paid for before it.
static KEPT_PIECES: std::sync::Mutex<Vec<(String, KeptPiece)>> = std::sync::Mutex::new(Vec::new());
const KEPT_PIECES_MOST: usize = 64;

/// A piece's words, and its length when that is known.
type KeptPiece = (String, Option<f64>);

fn kept_pieces() -> std::sync::MutexGuard<'static, Vec<(String, KeptPiece)>> {
    KEPT_PIECES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The fields that tell OpenAI's models what words to expect.
fn openai_words(model: &str, keywords: &[String]) -> Vec<(&'static str, String)> {
    if keywords.is_empty() || model.contains("diarize") {
        // The model that tells speakers apart takes none.
        return Vec::new();
    }
    if model.starts_with("gpt-transcribe") {
        return keywords.iter().map(|k| ("keywords[]", k.clone())).collect();
    }
    vec![("prompt", keywords.join(", "))]
}

fn openai(
    ctx: &Ctx<'_>,
    base: &str,
    key: &str,
    model: &str,
    path: &Path,
) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let ext = speech::extension(&path.display().to_string());
    if !OPENAI_FORMATS.contains(&ext.as_str()) {
        return Err(JobError::Other(format!(
            "{name}: OpenAI가 받지 않는 형식입니다 (flac·mp3·mp4·mpeg·mpga·m4a·ogg·wav·webm)"
        )));
    }
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    let secrets = ctx.secrets_with(key);
    let url = format!("{base}/v1/audio/transcriptions");
    let model = if model.trim().is_empty() {
        "gpt-transcribe"
    } else {
        model.trim()
    };
    let lang = iso639(&ctx.language);
    let wav = (ext == "wav")
        .then(|| speech::wav_info_file(path).ok())
        .flatten();
    // (a piece's header and sample bytes, or None for the whole file; its length in
    // seconds when known). Pieces are read from the file as each one is sent.
    type Piece = (Option<(speech::WavInfo, u64, u64)>, Option<f64>);
    let pieces: Vec<Piece> = if size <= OPENAI_MAX_BYTES {
        vec![(None, wav.map(|i| i.seconds()))]
    } else if let Some(info) = wav {
        if !speech::splits(&info) {
            let code = info.format;
            return Err(JobError::Other(format!(
                "{name}: 이 WAV 형식(코드 {code})은 나눌 수 없습니다 — 25MB 이하로 줄이거나 RTZR·CLOVA·Gemini 엔진을 쓰세요"
            )));
        }
        speech::wav_pieces_at_pauses(path, &info, OPENAI_PIECE_BYTES)
            .into_iter()
            .map(|(at, n)| {
                let secs = n as f64 / (f64::from(info.rate) * f64::from(info.block_align));
                (Some((info, at, n)), Some(secs))
            })
            .collect()
    } else {
        return Err(JobError::Other(format!(
            "{name}: OpenAI는 25MB까지 받습니다 — WAV가 아닌 긴 녹음은 RTZR·CLOVA·Gemini 엔진을 쓰세요"
        )));
    };
    // Each request waits for its transcript too: the longest piece's answer time on top.
    let longest = pieces
        .iter()
        .try_fold(0.0_f64, |m, (_, s)| s.map(|s| m.max(s)));
    let client = crate::http::api_client(
        speech::upload_time(OPENAI_MAX_BYTES) + speech::answer_time(longest),
    )
    .map_err(JobError::Network)?;
    let words = openai_words(model, &ctx.keywords);
    // What a piece's words depend on: the file as it is now, the model and what it is told.
    let stamp = crate::runctl::FileStamp::of(path).key();
    let about = format!(
        "{}|{stamp}|{base}|{model}|{lang:?}|{words:?}",
        path.display()
    );
    let name_of = |i: usize| {
        let at = pieces[i].0.as_ref().map(|(_, at, n)| (*at, *n));
        format!("{about}|{at:?}")
    };
    let mut texts = Vec::new();
    // What this run is billed for.
    let mut asked = 0u64;
    let mut seconds = 0.0;
    let mut all_known = true;
    for (i, (piece, secs)) in pieces.iter().enumerate() {
        let its_name = name_of(i);
        let kept = kept_pieces()
            .iter()
            .find(|(k, _)| *k == its_name)
            .map(|(_, v)| v.0.clone());
        if let Some(text) = kept {
            texts.push(text);
            continue;
        }
        (ctx.progress)(if pieces.len() > 1 {
            format!("{name} · OpenAI · {}/{}", i + 1, pieces.len())
        } else {
            format!("{name} · OpenAI")
        });
        let t = ctx.try_with(None, &secrets, &["insufficient_quota"]);
        let sent = speech::send(&t, &mut || {
            let mut mp = match piece {
                Some((info, at, n)) => speech::Multipart::new().wav_piece(
                    "file",
                    &format!("part{}.wav", i + 1),
                    info,
                    path,
                    *at,
                    *n,
                ),
                None => speech::Multipart::new().file("file", path, speech::mime_of(&ext), 0, size),
            };
            mp = mp.text("model", model).text("response_format", "json");
            if let Some(l) = &lang {
                mp = mp.text("language", l);
            }
            for (field, word) in &words {
                mp = mp.text(field, word);
            }
            let (ctype, body) = mp.body()?;
            Ok(client
                .post(&url)
                .bearer_auth(key)
                .header("content-type", ctype)
                .body(body))
        })
        .and_then(|held| speech::json_of(held, &secrets));
        let v = match sent {
            Ok(v) => v,
            // The pieces before it were billed: their minutes stay on the card.
            Err(e) if asked > 0 => {
                let priced = model == "gpt-transcribe" && all_known;
                return Err(JobError::SpentPriced(
                    Box::new(e),
                    Usage {
                        calls: asked,
                        ..Usage::default()
                    },
                    priced.then_some(seconds / 60.0 * OPENAI_USD_PER_MIN),
                ));
            }
            Err(e) => return Err(e),
        };
        asked += 1;
        let text = v["text"].as_str().unwrap_or("").trim().to_string();
        let used = (v["usage"]["type"] == "duration")
            .then(|| v["usage"]["seconds"].as_f64())
            .flatten()
            .or(*secs);
        if pieces.len() > 1 {
            let mut kept = kept_pieces();
            if kept.len() >= KEPT_PIECES_MOST {
                kept.remove(0);
            }
            kept.push((its_name, (text.clone(), used)));
        }
        texts.push(text);
        match used {
            Some(s) => seconds += s,
            None => all_known = false,
        }
    }
    // Whole now: run again, the recording is listened to again.
    kept_pieces().retain(|(k, _)| !k.starts_with(&about));
    let priced = model == "gpt-transcribe" && all_known;
    Ok(Heard {
        text: texts
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        seconds: all_known.then_some(seconds),
        cost: priced.then_some(seconds / 60.0 * OPENAI_USD_PER_MIN),
        usage: Some(Usage {
            calls: asked,
            ..Usage::default()
        }),
        ..Heard::default()
    })
}

// ── Gemini ─────────────────────────────────────────────────────────

/// Inline audio while the whole request stays under 20 MB; above, the Files API.
pub const GEMINI_INLINE_BYTES: u64 = 20_000_000;

fn gemini_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "wav" => "audio/wav",
        "mp3" => "audio/mp3",
        "aiff" | "aif" => "audio/aiff",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/m4a",
        "opus" => "audio/opus",
        "webm" => "audio/webm",
        "mpeg" | "mpga" => "audio/mpeg",
        _ => return None,
    })
}

/// Gemini's model made for transcripts, used unless the settings name another.
pub const GEMINI_TRANSCRIBE: &str = "gemini-transcribe-1";

/// The longest recording it tells speakers apart in.
const DIARIZE_SECONDS: f64 = 15.0 * 60.0;

fn is_transcriber(model: &str) -> bool {
    model
        .trim()
        .trim_start_matches("models/")
        .starts_with("gemini-transcribe")
}

/// The spoken language as the transcript model takes it. None: it finds out by itself.
fn bcp47(language: &str) -> Option<&'static str> {
    Some(match iso639(language)?.as_str() {
        "ko" => "ko-KR",
        "ja" => "ja-JP",
        "en" => "en-US",
        "de" => "de-DE",
        "fr" => "fr-FR",
        _ => return None,
    })
}

/// The transcript model's settings (it takes no instruction).
fn transcriber_config(diarize: bool, language: &str, keywords: &[String]) -> serde_json::Value {
    let mut c = serde_json::Map::new();
    if diarize {
        c.insert("diarization".into(), true.into());
    }
    if let Some(l) = bcp47(language) {
        c.insert("languageCodes".into(), serde_json::json!([l]));
    }
    if !keywords.is_empty() {
        c.insert("customVocabulary".into(), serde_json::json!(keywords));
    }
    serde_json::json!({"audioTranscriptionConfig": c})
}

/// The answer's pieces with the speaker each is labelled with. Empty when none is.
fn labelled(parts: &serde_json::Value) -> Vec<(Option<String>, String)> {
    let said: Vec<_> = parts
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["thought"] != true)
        .filter_map(|p| {
            let said = &p["audioTranscription"];
            let text = said["text"].as_str().or_else(|| p["text"].as_str())?;
            Some((
                said["speakerLabel"].as_str().map(str::to_string),
                text.to_string(),
            ))
        })
        .collect();
    if said.iter().any(|(who, _)| who.is_some()) {
        said
    } else {
        Vec::new()
    }
}

/// What Gemini is asked.
pub fn gemini_instruction(diarize: bool, language: &str) -> String {
    let mut s =
        String::from("Generate a verbatim transcript of the speech in its original language.");
    if let Some(l) = iso639(language) {
        s.push_str(&format!(
            " The speech is expected to be mostly in language '{l}'."
        ));
    }
    if diarize {
        s.push_str(" Label speakers as 화자 1, 화자 2 … if there are several, one line per turn as '화자 N: …'.");
    }
    s.push_str(" Output only the transcript.");
    s
}

fn gemini(
    ctx: &Ctx<'_>,
    endpoint: &str,
    key: &str,
    model: &str,
    path: &Path,
) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let ext = speech::extension(&path.display().to_string());
    let mime = gemini_mime(&ext).ok_or_else(|| {
        JobError::Other(format!(
            "{name}: Gemini가 받지 않는 형식입니다 (wav·mp3·aiff·aac·ogg·flac·m4a·opus·webm)"
        ))
    })?;
    let model = model.trim().trim_start_matches("models/");
    if model.is_empty()
        || model.starts_with('.')
        || !model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return Err(JobError::Other(format!(
            "Gemini 모델 이름이 올바르지 않습니다: {model}"
        )));
    }
    let base = speech::origin_of(endpoint)
        .ok_or_else(|| JobError::Other("Gemini 주소가 올바르지 않습니다".to_string()))?;
    let base = speech::check_base(&base, "Gemini")?;
    let url = endpoint.trim().replace("{model}", model);
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    let secrets = ctx.secrets_with(key);
    let t = ctx.try_with(None, &secrets, &[]);
    let seconds = speech::wav_info_file(path).ok().map(|i| i.seconds());
    // The transcript request waits for the whole transcript (up to 65,536 tokens).
    let client = crate::http::api_client(speech::upload_time(size) + speech::answer_time(seconds))
        .map_err(JobError::Network)?;
    let mut uploaded: Option<String> = None;
    let part = if size.div_ceil(3) * 4 + 64 * 1024 <= GEMINI_INLINE_BYTES {
        (ctx.progress)(format!("{name} · Gemini"));
        let bytes = std::fs::read(path)
            .map_err(|e| JobError::Other(format!("{name}: 파일을 읽지 못했습니다 ({e})")))?;
        serde_json::json!({"inlineData": {"mimeType": mime, "data": crate::llm::base64(&bytes)}})
    } else {
        (ctx.progress)(format!("{name} · Gemini · {}", ctx.word("올리는 중")));
        let (file_name, uri, file) = put_file(&t, &client, &base, key, path, mime, size)?;
        uploaded = Some(file_name.clone());
        let ready = wait_file_active(&t, &client, &base, key, &file_name, &file);
        if let Err(e) = ready {
            delete_file(&client, &base, key, &file_name);
            return Err(match e {
                Unready::Failed => {
                    JobError::Other("Gemini가 올린 녹음을 처리하지 못했습니다 (FAILED)".to_string())
                }
                Unready::Other(e) => *e,
            });
        }
        serde_json::json!({"fileData": {"mimeType": mime, "fileUri": uri}})
    };
    let body = if is_transcriber(model) {
        serde_json::json!({
            "contents": [{"role": "user", "parts": [part]}],
            "store": false,
            "generationConfig": transcriber_config(ctx.diarize, &ctx.language, &ctx.keywords),
        })
    } else {
        serde_json::json!({
            "contents": [{"role": "user", "parts": [part, {"text": gemini_instruction(ctx.diarize, &ctx.language)}]}],
            "store": false,
            "generationConfig": {"maxOutputTokens": 65_536},
        })
    };
    (ctx.progress)(format!("{name} · Gemini · {}", ctx.word("받아 적는 중")));
    let answer = speech::send(&t, &mut || {
        Ok(client.post(&url).header("x-goog-api-key", key).json(&body))
    })
    .and_then(|held| speech::json_of(held, &secrets));
    if let Some(file_name) = &uploaded {
        delete_file(&client, &base, key, file_name);
    }
    let v = answer?;
    let first = &v["candidates"][0];
    let finish = first["finishReason"].as_str().unwrap_or("");
    if let Some(reason) = v["promptFeedback"]["blockReason"].as_str() {
        return Err(JobError::Other(format!(
            "{name}: Gemini가 요청을 차단했습니다({reason})"
        )));
    }
    let pieces: Vec<&str> = first["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["thought"] != true)
        .filter_map(|p| {
            p["text"]
                .as_str()
                .or_else(|| p["audioTranscription"]["text"].as_str())
        })
        .collect();
    // The transcript model's pieces are phrases; the language model's are one text cut up.
    let text = if is_transcriber(model) {
        let phrases = pieces.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
        phrases.collect::<Vec<_>>().join(" ")
    } else {
        pieces.concat()
    };
    let u = &v["usageMetadata"];
    let usage = u.is_object().then(|| {
        let prompt = u["promptTokenCount"].as_u64().unwrap_or(0);
        let cached = u["cachedContentTokenCount"]
            .as_u64()
            .unwrap_or(0)
            .min(prompt);
        let thoughts = u["thoughtsTokenCount"].as_u64().unwrap_or(0);
        Usage {
            calls: 1,
            input: prompt - cached,
            cache_read: cached,
            output: u["candidatesTokenCount"].as_u64().unwrap_or(0) + thoughts,
            reasoning: thoughts,
            ..Usage::default()
        }
    });
    let segments = labelled(&first["content"]["parts"]);
    let cut = finish == "MAX_TOKENS" || finish == "CONTINUATION";
    let ended = cut || matches!(finish, "" | "STOP" | "FINISH_REASON_UNSPECIFIED");
    let withheld = matches!(
        finish,
        "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII"
    );
    // Billed all the same.
    if withheld || (!ended && text.trim().is_empty() && segments.is_empty()) {
        return Err(JobError::NoAnswer(
            format!("{name}: Gemini가 받아 적기를 중단했습니다({finish})"),
            usage,
        ));
    }
    if text.trim().is_empty() && segments.is_empty() && cut {
        return Err(JobError::NoAnswer(
            "출력 한도에 닿아 녹취가 비었습니다 — 녹음을 나누어 다시 실행하세요".to_string(),
            usage,
        ));
    }
    let cost = usage
        .as_ref()
        .and_then(|used| gemini_cost(model, used, u, chrono::Utc::now()));
    Ok(Heard {
        text: text.trim().to_string(),
        segments,
        seconds,
        usage,
        cost,
        cut,
        broke: (!ended).then(|| finish.to_string()),
    })
}

/// What a transcript cost: the audio part of the prompt at the model's audio price where it
/// has its own (priced as text, Gemini 3.1 Flash-Lite's audio cost half its price). The
/// audio part is what `promptTokensDetails` says; without it, all the input not served
/// from the cache (the instruction is a few dozen tokens), which errs on the dear side.
pub fn gemini_cost(
    model: &str,
    used: &Usage,
    meta: &serde_json::Value,
    at: chrono::DateTime<chrono::Utc>,
) -> Option<f64> {
    let details = meta["promptTokensDetails"].as_array();
    let audio = match details {
        Some(d) => d
            .iter()
            .filter(|p| p["modality"] == "AUDIO")
            .filter_map(|p| p["tokenCount"].as_u64())
            .sum(),
        None => used.input,
    };
    crate::pricing::cost_with_audio(model, used, audio, at)
}

/// Uploads a file to Gemini (its resumable upload, in one piece): its name there, its address,
/// and what was said about it.
fn put_file(
    t: &Try<'_, '_>,
    client: &reqwest::blocking::Client,
    base: &str,
    key: &str,
    path: &Path,
    mime: &str,
    size: u64,
) -> Result<(String, String, serde_json::Value), JobError> {
    let meta = serde_json::json!({"file": {"display_name": speech::file_label(path)}});
    let held = speech::send(t, &mut || {
        Ok(client
            .post(format!("{base}/upload/v1beta/files"))
            .header("x-goog-api-key", key)
            .header("X-Goog-Upload-Protocol", "resumable")
            .header("X-Goog-Upload-Command", "start")
            .header("X-Goog-Upload-Header-Content-Length", size.to_string())
            .header("X-Goog-Upload-Header-Content-Type", mime)
            .json(&meta))
    })?;
    let upload_url = held
        .resp
        .headers()
        .get("x-goog-upload-url")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| JobError::Parse("Gemini가 올릴 주소를 주지 않았습니다".to_string()))?;
    drop(held);
    let held = speech::send(t, &mut || {
        Ok(client
            .post(&upload_url)
            .header("x-goog-api-key", key)
            .header("X-Goog-Upload-Offset", "0")
            .header("X-Goog-Upload-Command", "upload, finalize")
            .body(speech::file_body(path, 0, size)?))
    })?;
    let mut v = speech::json_of(held, t.secrets)?;
    let file_name = v["file"]["name"].as_str().unwrap_or("").to_string();
    let uri = v["file"]["uri"].as_str().unwrap_or("").to_string();
    if !file_name.starts_with("files/")
        || !file_name[6..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || uri.is_empty()
    {
        return Err(JobError::Parse(
            "Gemini가 올린 파일 이름을 주지 않았습니다".to_string(),
        ));
    }
    Ok((file_name, uri, v["file"].take()))
}

/// A file uploaded to Gemini for one question: taken away from there with this.
pub(crate) struct Uploaded {
    pub uri: String,
    name: String,
    client: reqwest::blocking::Client,
    base: String,
    key: String,
}

impl Drop for Uploaded {
    fn drop(&mut self) {
        delete_file(&self.client, &self.base, &self.key, &self.name);
    }
}

/// Uploads a video for a question about it, and waits until Gemini can read it.
pub(crate) fn upload_video(
    endpoint: &str,
    key: &str,
    path: &Path,
    mime: &str,
    deadline: Instant,
    pace: Pace,
    stop: &dyn Fn() -> bool,
) -> Result<Uploaded, JobError> {
    let base = speech::origin_of(endpoint)
        .ok_or_else(|| JobError::Other("Gemini 주소가 올바르지 않습니다".to_string()))?;
    let base = speech::check_base(&base, "Gemini")?;
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(e.to_string()))?
        .len();
    let secrets = [key.to_string()];
    let t = Try {
        gate: None,
        pace,
        deadline,
        stop,
        secrets: &secrets,
        final_codes: &[],
    };
    let client = crate::http::api_client(speech::upload_time(size)).map_err(JobError::Network)?;
    let (name, uri, file) = put_file(&t, &client, &base, key, path, mime, size)?;
    let up = Uploaded {
        uri,
        name,
        client,
        base,
        key: key.to_string(),
    };
    match wait_file_active(&t, &up.client, &up.base, &up.key, &up.name, &file) {
        Ok(()) => Ok(up),
        Err(Unready::Other(e)) => Err(*e),
        Err(Unready::Failed) => Err(JobError::Other(
            "Gemini가 올린 영상을 처리하지 못했습니다 (FAILED)".to_string(),
        )),
    }
}

/// Why an uploaded file cannot be used.
enum Unready {
    /// Gemini could make nothing of it.
    Failed,
    Other(Box<JobError>),
}

impl From<JobError> for Unready {
    fn from(e: JobError) -> Self {
        Self::Other(Box::new(e))
    }
}

fn wait_file_active(
    t: &Try<'_, '_>,
    client: &reqwest::blocking::Client,
    base: &str,
    key: &str,
    name: &str,
    first: &serde_json::Value,
) -> Result<(), Unready> {
    let mut state = first["state"].as_str().map(str::to_string);
    loop {
        match state.as_deref() {
            None | Some("ACTIVE") => return Ok(()),
            Some("FAILED") => return Err(Unready::Failed),
            _ => {}
        }
        speech::pause(t.pace.poll_gemini, t.deadline, t.stop).map_err(JobError::from)?;
        // Still being worked on: the job does not hang.
        crate::retry::news();
        let v = speech::poll(t, &mut || {
            Ok(client
                .get(format!("{base}/v1beta/{name}"))
                .header("x-goog-api-key", key))
        })?;
        state = Some(v["state"].as_str().unwrap_or("ACTIVE").to_string());
    }
}

/// Best effort: a file left there expires on its own after two days.
fn delete_file(client: &reqwest::blocking::Client, base: &str, key: &str, name: &str) {
    let _ = client
        .delete(format!("{base}/v1beta/{name}"))
        .header("x-goog-api-key", key)
        .send();
}

// ── RTZR ───────────────────────────────────────────────────────────

const RTZR_FORMATS: &[&str] = &["mp4", "m4a", "mp3", "amr", "flac", "wav"];
const MAX_2GB: u64 = 2 * 1024 * 1024 * 1024;

/// Access tokens by (address, client id): (token, unix expiry). Six hours each.
static RTZR_TOKENS: std::sync::Mutex<Vec<(String, String, String, i64)>> =
    std::sync::Mutex::new(Vec::new());

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

fn rtzr_token(
    t: &Try<'_, '_>,
    base: &str,
    id: &str,
    secret: &str,
    renew: bool,
) -> Result<String, JobError> {
    {
        let mut cache = RTZR_TOKENS.lock().unwrap_or_else(|p| p.into_inner());
        if renew {
            cache.retain(|(b, i, _, _)| !(b == base && i == id));
        }
        if let Some((_, _, tok, exp)) = cache.iter().find(|(b, i, _, _)| b == base && i == id)
            && exp - now_unix() > 30 * 60
        {
            return Ok(tok.clone());
        }
    }
    let client = crate::http::api_client(Duration::from_secs(60)).map_err(JobError::Network)?;
    let form = format!(
        "client_id={}&client_secret={}",
        crate::media::url_encode(id),
        crate::media::url_encode(secret)
    );
    let held = speech::send(t, &mut || {
        Ok(client
            .post(format!("{base}/v1/authenticate"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form.clone()))
    })
    .map_err(|e| match e {
        JobError::ApiStatus(401, m) => JobError::ApiStatus(
            401,
            format!("RTZR 인증 실패 — 설정의 client_id·client_secret을 확인하세요 ({m})"),
        ),
        other => other,
    })?;
    let v = speech::json_of(held, t.secrets)?;
    let token = v["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| JobError::Parse("RTZR가 access_token을 주지 않았습니다".to_string()))?
        .to_string();
    let exp = v["expire_at"]
        .as_i64()
        .unwrap_or_else(|| now_unix() + 6 * 3600);
    let mut cache = RTZR_TOKENS.lock().unwrap_or_else(|p| p.into_inner());
    cache.retain(|(b, i, _, _)| !(b == base && i == id));
    cache.push((base.to_string(), id.to_string(), token.clone(), exp));
    Ok(token)
}

pub fn rtzr_config(
    cfg: &speech::RtzrConfig,
    diarize: bool,
    language: &str,
    keywords: &[String],
) -> serde_json::Value {
    let whisper = cfg.model == "whisper";
    let mut c = serde_json::json!({
        "model_name": if whisper { "whisper" } else { "sommers" },
        "use_diarization": diarize,
        "use_itn": true,
        "use_disfluency_filter": true,
        "use_profanity_filter": false,
        "use_paragraph_splitter": true,
        "domain": if cfg.domain == "CALL" { "CALL" } else { "GENERAL" },
    });
    if diarize {
        c["diarization"] = serde_json::json!({"spk_count": 0});
    }
    if whisper {
        c["language"] = match iso639(language).as_deref() {
            Some(l @ ("ko" | "ja")) => l.to_string(),
            _ => "detect".to_string(),
        }
        .into();
    }
    if !keywords.is_empty() {
        c["keywords"] = keywords.to_vec().into();
    }
    c
}

fn rtzr(ctx: &Ctx<'_>, cfg: &speech::RtzrConfig, path: &Path) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let ext = speech::extension(&path.display().to_string());
    if !RTZR_FORMATS.contains(&ext.as_str()) {
        return Err(JobError::Other(format!(
            "{name}: RTZR가 받지 않는 형식입니다 (mp4·m4a·mp3·amr·flac·wav)"
        )));
    }
    let (id, secret) = (cfg.client_id.trim(), cfg.client_secret.trim());
    if id.is_empty() || secret.is_empty() {
        return Err(JobError::Other(
            "RTZR 키(client_id·client_secret)가 없습니다 — 설정 › 모델 › 음성 → 텍스트에서 넣으세요"
                .to_string(),
        ));
    }
    let base = speech::check_base(&cfg.base_url, "RTZR")?;
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    if size > MAX_2GB {
        return Err(JobError::Other(format!("{name}: RTZR는 2GB까지 받습니다")));
    }
    let mut secrets = ctx.secrets_with(id);
    secrets.push(secret.to_string());
    let config = rtzr_config(cfg, ctx.diarize, &ctx.language, &ctx.keywords).to_string();
    let client = crate::http::api_client(speech::upload_time(size)).map_err(JobError::Network)?;
    (ctx.progress)(format!("{name} · RTZR · {}", ctx.word("올리는 중")));
    let mut renew = false;
    let job = loop {
        let t = ctx.try_with(None, &secrets, &["A0001"]);
        let token = rtzr_token(&t, &base, id, secret, renew)?;
        let mut all = secrets.clone();
        all.push(token.clone());
        let t = ctx.try_with(None, &all, &["A0001"]);
        let sent = speech::send(&t, &mut || {
            let (ctype, body) = speech::Multipart::new()
                .text("config", &config)
                .file("file", path, speech::mime_of(&ext), 0, size)
                .body()?;
            Ok(client
                .post(format!("{base}/v1/transcribe"))
                .bearer_auth(&token)
                .header("content-type", ctype)
                .body(body))
        });
        match sent {
            // An expired or revoked token: one fresh one.
            Err(JobError::ApiStatus(401, _)) if !renew => renew = true,
            Err(e) => return Err(rtzr_error(e)),
            Ok(held) => {
                let v = speech::json_of(held, &all)?;
                let job = v["id"].as_str().unwrap_or("").to_string();
                if job.is_empty()
                    || !job
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return Err(JobError::Parse(
                        "RTZR가 작업 번호(id)를 주지 않았습니다".to_string(),
                    ));
                }
                break (job, token, all);
            }
        }
    };
    let (job, mut token, mut all) = job;
    // From here the job is RTZR's (and billed): nothing below uploads it again.
    let lost = |e: JobError| speech::after_accept(e, &name, "RTZR", &job);
    // A status check is small: one that hangs is asked again, not waited on for as long
    // as the upload could take.
    let poller = crate::http::api_client(Duration::from_secs(120)).map_err(JobError::Network)?;
    let started = Instant::now();
    let mut renewed = false;
    loop {
        speech::pause(ctx.pace.poll_rtzr, ctx.deadline, ctx.stop).map_err(|s| lost(s.into()))?;
        let t = ctx.try_with(None, &all, &["A0001"]);
        let checked = speech::poll(&t, &mut || {
            Ok(poller
                .get(format!("{base}/v1/transcribe/{job}"))
                .bearer_auth(&token))
        });
        let v = match checked {
            Ok(v) => {
                renewed = false;
                v
            }
            // The token ran out while the job ran (a token lives six hours and is reused
            // until half an hour before its end; a job can take hours): a fresh one.
            Err(JobError::ApiStatus(401, _)) if !renewed => {
                renewed = true;
                let auth = ctx.try_with(None, &secrets, &["A0001"]);
                token = rtzr_token(&auth, &base, id, secret, true).map_err(lost)?;
                all.push(token.clone());
                continue;
            }
            Err(e) => return Err(lost(rtzr_error(e))),
        };
        match v["status"].as_str().unwrap_or("") {
            "completed" => {
                let utter = v["results"]["utterances"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let mut end_ms = 0i64;
                let segments: Vec<(Option<String>, String)> = utter
                    .iter()
                    .map(|u| {
                        end_ms = end_ms.max(
                            u["start_at"].as_i64().unwrap_or(0)
                                + u["duration"].as_i64().unwrap_or(0),
                        );
                        (
                            u.get("spk").filter(|s| !s.is_null()).map(|s| s.to_string()),
                            u["msg"].as_str().unwrap_or("").trim().to_string(),
                        )
                    })
                    .collect();
                return Ok(Heard {
                    text: segments
                        .iter()
                        .map(|(_, t)| t.as_str())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    segments,
                    seconds: (end_ms > 0).then_some(end_ms as f64 / 1000.0),
                    ..Heard::default()
                });
            }
            "failed" => {
                return Err(JobError::Other(format!(
                    "{name}: RTZR 인식 실패 ({})",
                    speech::error_line(&v["error"].to_string(), &all)
                )));
            }
            other => (ctx.progress)(format!(
                "{name} · RTZR · {} · {}",
                if other.is_empty() {
                    ctx.word("받아 적는 중")
                } else {
                    other
                },
                speech::duration_text(ctx.lang, started.elapsed().as_secs_f64())
            )),
        }
    }
}

/// RTZR's codes in words the person can act on.
fn rtzr_error(e: JobError) -> JobError {
    let hint = |m: &str| -> Option<&'static str> {
        if m.contains("A0001") {
            Some("RTZR 사용량 한도를 넘었습니다")
        } else if m.contains("H0005") {
            Some("RTZR: 파일이 너무 큽니다")
        } else if m.contains("H0006") {
            Some("RTZR: 녹음이 너무 깁니다 (4시간까지)")
        } else if m.contains("H0001") || m.contains("H0010") {
            Some("RTZR가 받지 않는 파일 형식입니다")
        } else if m.contains("H0007") {
            Some("RTZR 결과가 만료되었습니다 — 다시 실행하세요")
        } else {
            None
        }
    };
    match e {
        JobError::ApiStatus(s, m) => match hint(&m) {
            Some(h) => JobError::ApiStatus(s, format!("{h} ({m})")),
            None => JobError::ApiStatus(s, m),
        },
        other => other,
    }
}

// ── CLOVA Speech ───────────────────────────────────────────────────

const CLOVA_FORMATS: &[&str] = &[
    "mp3", "aac", "ac3", "ogg", "flac", "wav", "m4a", "avi", "mp4", "mov", "wmv", "flv", "mkv",
];
const CLOVA_SYNC_SECONDS: f64 = 2.0 * 3600.0;

pub fn clova_params(
    cfg: &speech::ClovaConfig,
    diarize: bool,
    keywords: &[String],
    completion: &str,
) -> serde_json::Value {
    const LANGS: [&str; 6] = ["ko-KR", "en-US", "enko", "ja", "zh-cn", "zh-tw"];
    let language = if LANGS.contains(&cfg.language.as_str()) {
        cfg.language.as_str()
    } else {
        "ko-KR"
    };
    let mut p = serde_json::json!({
        "language": language,
        "completion": completion,
        "resultToObs": false,
        "wordAlignment": true,
        "fullText": true,
        "noiseFiltering": true,
        "diarization": {"enable": diarize},
        "sed": {"enable": false},
        "format": "JSON",
    });
    if !keywords.is_empty() {
        let words: Vec<String> = keywords.iter().map(|k| k.replace(',', " ")).collect();
        p["boostings"] = serde_json::json!([{"words": words.join(","), "weight": 2.0}]);
    }
    p
}

fn clova_message(code: &str) -> &'static str {
    match code {
        "ERROR_INVALID_SECRET" => "Secret Key 또는 Invoke URL이 올바르지 않습니다",
        "ERROR_TOO_MANY_JOBS" => "동시에 처리 중인 작업이 너무 많습니다 — 잠시 뒤 다시 실행하세요",
        "ERROR_AUDIO_EMPTY" => "녹음에 소리가 없습니다",
        "ERROR_AUDIO_CONVERSION" => "녹음 형식을 변환하지 못했습니다",
        "ERROR_TOKEN_INVALID" => "작업 토큰이 올바르지 않습니다",
        "ERROR_GATEWAY_TIMEOUT" => "CLOVA 게이트웨이 시간 초과 — 다시 실행하세요",
        "ERROR_SERVER_BUSY" => "CLOVA 서버가 바쁩니다 — 잠시 뒤 다시 실행하세요",
        "TIMEOUT" => "CLOVA 처리 시간이 초과되었습니다",
        _ => "CLOVA 인식에 실패했습니다",
    }
}

/// The submit was refused because async needs a callback (as the delivery table says).
fn wants_callback(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("callback")
        && (text.contains("ERROR_REQUEST_PARAMETER")
            || text.contains("ERROR_PARAMS_FORMAT_INVALID")
            || low.contains("required"))
}

fn clova_heard(v: &serde_json::Value) -> Heard {
    let mut end = 0i64;
    let segments: Vec<(Option<String>, String)> = v["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            end = end.max(s["end"].as_i64().unwrap_or(0));
            let label = [&s["speaker"]["label"], &s["diarization"]["label"]]
                .into_iter()
                .find_map(|l| match l {
                    serde_json::Value::String(x) if !x.is_empty() => Some(x.clone()),
                    serde_json::Value::Number(n) => Some(n.to_string()),
                    _ => None,
                });
            (label, s["text"].as_str().unwrap_or("").trim().to_string())
        })
        .collect();
    Heard {
        text: v["text"].as_str().unwrap_or("").trim().to_string(),
        segments,
        seconds: (end > 0).then_some(end as f64 / 1000.0),
        ..Heard::default()
    }
}

fn clova(ctx: &Ctx<'_>, cfg: &speech::ClovaConfig, path: &Path) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let ext = speech::extension(&path.display().to_string());
    if !CLOVA_FORMATS.contains(&ext.as_str()) {
        return Err(JobError::Other(format!(
            "{name}: CLOVA Speech가 받지 않는 형식입니다 (mp3·aac·ac3·ogg·flac·wav·m4a·avi·mp4·mov·wmv·flv·mkv)"
        )));
    }
    let secret = cfg.secret_key.trim();
    if cfg.invoke_url.trim().is_empty() || secret.is_empty() {
        return Err(JobError::Other(
            "CLOVA Speech의 Invoke URL·Secret Key가 없습니다 — 설정 › 모델 › 음성 → 텍스트에서 넣으세요"
                .to_string(),
        ));
    }
    let invoke = speech::check_base(&cfg.invoke_url, "CLOVA Invoke URL")?;
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    if size > MAX_2GB {
        return Err(JobError::Other(format!(
            "{name}: CLOVA Speech는 2GB까지 받습니다"
        )));
    }
    let mut secrets = ctx.secrets_with(secret);
    secrets.push(invoke.clone());
    let t = ctx.try_with(None, &secrets, &[]);
    let upload = |completion: &str, timeout: Duration| -> Result<serde_json::Value, JobError> {
        let client = crate::http::api_client(timeout).map_err(JobError::Network)?;
        let params = clova_params(cfg, ctx.diarize, &ctx.keywords, completion).to_string();
        let sent = speech::send(&t, &mut || {
            let (ctype, body) = speech::Multipart::new()
                .file("media", path, speech::mime_of(&ext), 0, size)
                .text("params", &params)
                .text("type", "application/json")
                .body()?;
            Ok(client
                .post(format!("{invoke}/recognizer/upload"))
                .header("X-CLOVASPEECH-API-KEY", secret)
                .header("content-type", ctype)
                .body(body))
        });
        match sent {
            Ok(held) => speech::json_of(held, &secrets),
            Err(JobError::ApiStatus(401, m)) => Err(JobError::ApiStatus(
                401,
                format!("CLOVA: {} ({m})", clova_message("ERROR_INVALID_SECRET")),
            )),
            Err(e) => Err(e),
        }
    };
    (ctx.progress)(format!("{name} · CLOVA · {}", ctx.word("올리는 중")));
    let first = upload("async", speech::upload_time(size));
    let refused_async = match &first {
        Err(JobError::ApiStatus(400, m)) => wants_callback(m),
        Ok(v) => {
            v["result"].as_str().is_some_and(|r| r.starts_with("ERROR"))
                && wants_callback(&v.to_string())
        }
        _ => false,
    };
    let v = if refused_async {
        // Async without a callback is refused here: one sync request instead (2 h at most).
        let secs = speech::wav_info_file(path).ok().map(|i| i.seconds());
        if secs.is_some_and(|s| s > CLOVA_SYNC_SECONDS) {
            return Err(JobError::Other(format!(
                "{name}: CLOVA가 콜백 없는 비동기 처리를 받지 않아 동기 처리로 바꾸려 했지만, 2시간이 넘는 녹음은 동기 처리할 수 없습니다 — 녹음을 나누어 올리세요"
            )));
        }
        (ctx.progress)(format!("{name} · CLOVA · {}", ctx.word("동기 처리 중")));
        let left = ctx.deadline.saturating_duration_since(Instant::now());
        upload("sync", left.max(Duration::from_secs(60)))?
    } else {
        first?
    };
    let result = v["result"].as_str().unwrap_or("").to_string();
    if result == "COMPLETED" {
        return Ok(clova_heard(&v));
    }
    if result != "SUCCEEDED" {
        let msg = v["message"].as_str().unwrap_or("");
        return Err(JobError::Other(speech::scrub(
            &format!("{name}: {} ({result} {msg})", clova_message(&result)).replace(" )", ")"),
            &secrets,
        )));
    }
    let token = v["token"].as_str().unwrap_or("").to_string();
    if token.is_empty()
        || !token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(JobError::Parse(
            "CLOVA가 작업 토큰을 주지 않았습니다".to_string(),
        ));
    }
    let client = crate::http::api_client(Duration::from_secs(120)).map_err(JobError::Network)?;
    // From here the job is CLOVA's (and billed): nothing below uploads it again.
    let lost = |e: JobError| speech::after_accept(e, &name, "CLOVA", &token);
    let started = Instant::now();
    loop {
        speech::pause(ctx.pace.poll_clova, ctx.deadline, ctx.stop).map_err(|s| lost(s.into()))?;
        let v = speech::poll(&t, &mut || {
            Ok(client
                .get(format!("{invoke}/recognizer/{token}"))
                .header("X-CLOVASPEECH-API-KEY", secret))
        })
        .map_err(lost)?;
        let result = v["result"].as_str().unwrap_or("");
        match result {
            "COMPLETED" => return Ok(clova_heard(&v)),
            "WAITING" | "PROCESSING" | "" => (ctx.progress)(format!(
                "{name} · CLOVA · {} · {}",
                if result.is_empty() {
                    "PROCESSING"
                } else {
                    result
                },
                speech::duration_text(ctx.lang, started.elapsed().as_secs_f64())
            )),
            other => {
                let msg = v["message"].as_str().unwrap_or("");
                return Err(JobError::Other(speech::scrub(
                    &format!("{name}: {} ({other} {msg})", clova_message(other)).replace(" )", ")"),
                    &secrets,
                )));
            }
        }
    }
}

// ── The job ────────────────────────────────────────────────────────

/// Everything a transcript job needs, gathered on the window's thread (keys included).
#[derive(Clone)]
pub struct SttJob {
    pub engine: SttEngine,
    pub speech: SpeechConfig,
    pub diarize: bool,
    pub keywords: Vec<String>,
    pub gnani_key: Option<String>,
    /// The language model settings' OpenAI and Gemini endpoints and keys.
    pub openai_endpoint: String,
    pub openai_key: Option<String>,
    pub gemini_endpoint: String,
    pub gemini_key: Option<String>,
    pub gemini_model: String,
    /// For recordings the transcript model cannot tell the speakers of.
    pub gemini_chat_model: String,
    pub pace: Pace,
    pub gate: &'static Gate,
    pub limit: Duration,
    /// The UI's language, for the progress lines.
    pub lang: crate::i18n::Lang,
}

/// What a recording nobody speaks in ends with.
pub(crate) const NOTHING_SAID: &str = "인식된 말이 없습니다 (무음이거나 너무 짧은 녹음입니다)";

impl SttJob {
    /// Whether its engine can be asked: what it needs a key for has one.
    pub(crate) fn ready(&self) -> bool {
        let all = |keys: [&String; 2]| keys.iter().all(|k| !k.trim().is_empty());
        self.missing().is_none()
            && match self.engine {
                SttEngine::Rtzr => {
                    all([&self.speech.rtzr.client_id, &self.speech.rtzr.client_secret])
                }
                SttEngine::Clova => {
                    all([&self.speech.clova.invoke_url, &self.speech.clova.secret_key])
                }
                _ => true,
            }
    }

    /// What its engine is given with every recording.
    pub(crate) fn ctx<'a>(
        &self,
        stop: &'a dyn Fn() -> bool,
        progress: &'a dyn Fn(String),
    ) -> Ctx<'a> {
        let mut secrets = self.speech.secrets();
        secrets.extend(
            [&self.gnani_key, &self.openai_key, &self.gemini_key]
                .into_iter()
                .flatten()
                .filter(|k| !k.trim().is_empty())
                .cloned(),
        );
        Ctx {
            deadline: Instant::now() + self.limit,
            stop,
            progress,
            pace: self.pace,
            diarize: self.diarize,
            language: self.speech.stt_language.clone(),
            keywords: self.keywords.clone(),
            secrets,
            lang: self.lang,
        }
    }

    fn missing(&self) -> Option<JobError> {
        let none = |k: &Option<String>| k.as_deref().is_none_or(|k| k.trim().is_empty());
        match self.engine {
            SttEngine::Gnani if none(&self.gnani_key) => Some(JobError::MissingKey),
            SttEngine::OpenAi if none(&self.openai_key) => Some(JobError::MissingKey),
            SttEngine::Gemini if none(&self.gemini_key) => Some(JobError::MissingKey),
            SttEngine::ElevenLabs if none(&self.speech.eleven.key()) => Some(JobError::MissingKey),
            _ => None,
        }
    }

    /// The Gemini model for a recording. The transcript model tells speakers apart in 15
    /// minutes at most: a longer recording, or one whose length is not known, goes to the
    /// language model, which has no such limit.
    fn gemini_for(&self, path: &Path) -> &str {
        let short = || speech::wav_info_file(path).is_ok_and(|i| i.seconds() <= DIARIZE_SECONDS);
        if self.diarize && is_transcriber(&self.gemini_model) && !short() {
            &self.gemini_chat_model
        } else {
            &self.gemini_model
        }
    }

    /// One recording.
    fn one(&self, ctx: &Ctx<'_>, path: &Path) -> Result<Heard, JobError> {
        let key = |k: &Option<String>| k.clone().unwrap_or_default();
        match self.engine {
            SttEngine::Rtzr => rtzr(ctx, &self.speech.rtzr, path),
            SttEngine::Clova => clova(ctx, &self.speech.clova, path),
            SttEngine::OpenAi => {
                let base = speech::origin_of(&self.openai_endpoint).ok_or_else(|| {
                    JobError::Other("OpenAI 주소가 올바르지 않습니다".to_string())
                })?;
                let base = speech::check_base(&base, "OpenAI")?;
                openai(
                    ctx,
                    &base,
                    &key(&self.openai_key),
                    &self.speech.openai_model,
                    path,
                )
            }
            SttEngine::Gemini => {
                let model = self.gemini_for(path);
                let heard = gemini(
                    ctx,
                    &self.gemini_endpoint,
                    &key(&self.gemini_key),
                    model,
                    path,
                );
                // An answer cut empty was billed, at the price of the model that heard it.
                heard.map_err(|e| match e {
                    JobError::NoAnswer(msg, Some(used)) => {
                        let model = model.trim().trim_start_matches("models/");
                        let at = chrono::Utc::now();
                        let cost = crate::pricing::cost_with_audio(model, &used, used.input, at);
                        JobError::SpentPriced(Box::new(JobError::NoAnswer(msg, None)), used, cost)
                    }
                    e => e,
                })
            }
            SttEngine::ElevenLabs => {
                let cfg = &self.speech.eleven;
                crate::eleven::transcribe(ctx, cfg, &key(&cfg.key()), path)
            }
            SttEngine::Gnani => crate::gnani::transcribe(
                ctx,
                &self.speech.gnani.base_url,
                &key(&self.gnani_key),
                &self.speech.gnani,
                self.gate,
                path,
            ),
        }
    }

    /// `guess` for `total` seconds of sound (None: nobody knows how long). `gemini` is the
    /// model that hears it when the engine is Gemini.
    pub(crate) fn guess(
        &self,
        mut guess: crate::estimate::NodeGuess,
        total: Option<f64>,
        past: Option<u64>,
        gemini: &str,
    ) -> crate::estimate::NodeGuess {
        match self.engine {
            SttEngine::OpenAi => {
                let model = self.speech.openai_model.trim();
                guess.model = model.to_string();
                if model.is_empty() || model == "gpt-transcribe" {
                    guess.usd = total.map(|s| s / 60.0 * OPENAI_USD_PER_MIN);
                }
            }
            SttEngine::Gemini => {
                let model = gemini.trim().trim_start_matches("models/");
                let a_second = if is_transcriber(model) { 25.0 } else { 32.0 };
                guess.model = model.to_string();
                // A transcript runs to about 4 tokens a second of speech.
                guess.output = match (past, total) {
                    (Some(p), _) => p * guess.calls,
                    (None, Some(s)) => ((s * 4.0).ceil() as u64).max(crate::estimate::OUTPUT_GUESS),
                    (None, None) => crate::estimate::OUTPUT_GUESS * guess.calls,
                };
                guess.from_records = past.is_some();
                if let Some(s) = total {
                    guess.input = (s * a_second).ceil() as u64;
                    let used = Usage {
                        calls: guess.calls,
                        input: guess.input,
                        output: guess.output,
                        ..Usage::default()
                    };
                    guess.usd = crate::pricing::cost_with_audio(
                        model,
                        &used,
                        guess.input,
                        chrono::Utc::now(),
                    );
                }
            }
            SttEngine::ElevenLabs => {
                guess.model = self.speech.eleven.stt_model.trim().to_string();
                let terms = crate::eleven::has_terms(&self.keywords);
                guess.usd = total.map(|s| crate::eleven::hearing_usd(s, terms));
            }
            engine => guess.model = engine.label().to_string(),
        }
        guess
    }

    /// Transcribes every file in order; `progress` gets a short line now and then.
    pub fn run(
        &self,
        files: &[String],
        stop: &dyn Fn() -> bool,
        progress: &dyn Fn(String),
    ) -> JobResult {
        if files.is_empty() {
            return JobResult::Error(JobError::Other(
                "받아 적을 녹음이 없습니다 — 이 노드에 음성 파일을 넣거나 오디오 노드를 연결하세요"
                    .to_string(),
            ));
        }
        if let Some(e) = self.missing() {
            return JobResult::Error(e);
        }
        let ctx = self.ctx(stop, progress);
        let mut texts = Vec::new();
        let mut bill = Bill::default();
        let mut last_model = String::new();
        for (i, file) in files.iter().enumerate() {
            let path = PathBuf::from(file);
            let name = speech::file_label(&path);
            if files.len() > 1 {
                progress(format!("{}/{} · {name}", i + 1, files.len()));
            }
            // One recording that fails fails the node: minutes from part of a meeting would
            // read as the whole of it. What the recordings before it cost stays billed.
            // A video goes as its sound alone (`filmsound`).
            let sound = match crate::filmsound::of(&ctx, &path) {
                Ok(s) => s,
                Err(e) => return JobResult::Error(self.spent(e, bill)),
            };
            let path = sound.as_ref().map_or(path.as_path(), |s| s.path());
            last_model = self.gemini_for(path).to_string();
            let heard = match self.one(&ctx, path) {
                Ok(h) => h,
                Err(e) => return JobResult::Error(self.spent(e, bill)),
            };
            bill.add(heard.usage.as_ref(), heard.cost, heard.seconds);
            let mut text = heard_text(&heard, self.diarize);
            if heard.cut {
                text.push_str("\n\n[잘림] 출력 한도에 닿아 녹취가 여기서 끊겼습니다 — 녹음을 나누어 다시 실행하세요");
            }
            // Kept, as it was paid for, but not as the whole of the recording.
            if let Some(finish) = &heard.broke {
                text.push_str("\n\n[잘림] ");
                text.push_str(&format!(
                    "{name}: Gemini가 받아 적기를 중단했습니다({finish})"
                ));
            }
            texts.push((name, text));
        }
        if texts.iter().all(|(_, t)| t.trim().is_empty()) {
            let none = JobError::Other(NOTHING_SAID.to_string());
            return JobResult::Error(self.spent(none, bill));
        }
        for (_, t) in texts.iter_mut().filter(|(_, t)| t.trim().is_empty()) {
            *t = "(인식된 말이 없습니다)".to_string();
        }
        let text = sections(&texts);
        let (usage, cost) = self.charge(&bill);
        let model = match self.engine {
            // The one that heard the last recording, when two shared them.
            SttEngine::Gemini => last_model,
            SttEngine::OpenAi => self.speech.openai_model.clone(),
            SttEngine::ElevenLabs => self.speech.eleven.stt_model.trim().to_string(),
            engine => engine.label().to_string(),
        };
        JobResult::Priced {
            text,
            usage,
            model,
            cost,
        }
    }

    /// The usage and USD of what `bill` holds, as the card shows them.
    fn charge(&self, bill: &Bill) -> (Option<Usage>, Option<f64>) {
        let cost = (!bill.unpriced).then_some(bill.cost);
        match self.engine {
            // Tokens, priced recording by recording (audio at its own price).
            SttEngine::Gemini => (bill.usage, cost),
            SttEngine::OpenAi | SttEngine::ElevenLabs => (
                bill.usage.or(Some(Usage {
                    calls: 1,
                    ..Usage::default()
                })),
                cost,
            ),
            _ => {
                // Billed in KRW or INR per hour, which the app's USD prices cannot hold: no
                // price, and the length goes on the card. Not into the text — the next node
                // (the minutes) would read a billing note as something said in the meeting.
                let audio_ms = if !bill.untimed && bill.seconds > 0.0 {
                    (bill.seconds * 1000.0).round() as u64
                } else {
                    0
                };
                (
                    Some(Usage {
                        calls: 1,
                        audio_ms,
                        ..Usage::default()
                    }),
                    None,
                )
            }
        }
    }

    /// `e` with what was billed before it (earlier recordings, the pieces of this one that
    /// went through, a Gemini answer cut empty): a failure part way used to drop it, so the
    /// card and the run's budget showed nothing for minutes already paid.
    fn spent(&self, e: JobError, mut bill: Bill) -> JobError {
        let e = match e {
            JobError::SpentPriced(inner, used, cost) => {
                bill.add(Some(&used), cost, None);
                *inner
            }
            other => other,
        };
        if !bill.billed {
            return e;
        }
        // Not a try the run repeats: it would send, and pay for, those recordings again.
        let e = crate::voice::late(e, true);
        match self.charge(&bill) {
            (Some(used), cost) => JobError::SpentPriced(Box::new(e), used, cost),
            (None, _) => e,
        }
    }
}

/// What the recordings heard so far were billed, added up.
#[derive(Clone, Copy, Debug, Default)]
struct Bill {
    /// Something was billed (a recording, or a piece of one).
    billed: bool,
    usage: Option<Usage>,
    cost: f64,
    /// A part had no USD price.
    unpriced: bool,
    seconds: f64,
    /// A part's length was not known.
    untimed: bool,
}

impl Bill {
    fn add(&mut self, usage: Option<&Usage>, cost: Option<f64>, seconds: Option<f64>) {
        self.billed = true;
        if let Some(u) = usage {
            self.usage.get_or_insert_with(Usage::default).add(u);
        }
        match cost {
            Some(c) => self.cost += c,
            None => self.unpriced = true,
        }
        match seconds {
            Some(s) => self.seconds += s,
            None => self.untimed = true,
        }
    }
}

/// How long a transcript job may take (a batch job of a four-hour recording waits in a
/// queue first).
pub const TRANSCRIBE_LIMIT: Duration = Duration::from_secs(6 * 3600);

/// The minutes prompt of the "녹음으로 문서 만들기" template. What a part is to hold is said
/// below the headings: said in them, it stood in the document ("참석자 (녹취록에서 알 수 있는
/// 경우만)", in 33 of 36 answers of a small model, 12-24).
pub const MINUTES_PROMPT: &str = "앞 노드의 녹취록으로 회의록을 작성하세요. 녹취록에 없는 내용은 지어내지 말고, 알 수 없으면 '확인 필요'라고 쓰세요.\n\n# (회의에 맞는 제목)\n## 참석자\n## 요약\n## 결정 사항\n## 할 일\n## 다음 회의\n## 남은 질문\n\n- 참석자는 녹취록에서 알 수 있는 사람만 쓰세요.\n- 요약은 3~5줄로 쓰세요.\n- 할 일마다 담당자와 기한을 함께 쓰세요.\n- '화자 N'이 누구인지 녹취록에서 드러나면 이름으로 바꾸고, 아니면 '화자 N'으로 두세요.";
/// The minutes prompt the template writes into its node, for the screen's language
/// (`Lang::instruction`): the Korean above on a Korean screen. The transcript labels its
/// speakers '화자 N' in every language.
pub(crate) fn minutes_prompt(lang: crate::i18n::Lang) -> String {
    lang.instruction(
        MINUTES_PROMPT,
        "Write meeting minutes from the previous node's transcript. Do not make up anything the transcript does not hold; where it cannot tell, write 'to be confirmed'.\n\n# (a title that fits the meeting)\n## Attendees\n## Summary\n## Decisions\n## Action items\n## Next meeting\n## Open questions\n\n- List only the attendees the transcript shows.\n- Keep the summary to 3-5 lines.\n- Give each action item its owner and due date.\n- Where the transcript shows who '화자 N' (speaker N) is, use the name; otherwise keep '화자 N'.",
        true,
    )
}
/// The prompt written beside a recording added to the canvas, for the screen's language
/// (`minutes_prompt`): a start to be edited.
pub(crate) fn analysis_prompt(lang: crate::i18n::Lang) -> String {
    lang.instruction(
        "앞 노드의 녹취록을 분석하세요. 녹취록에 없는 내용은 지어내지 말고, 알 수 없으면 '확인 필요'라고 쓰세요.\n\n## 핵심 요약\n## 주요 주제\n## 화자별 의견\n## 결정 사항과 할 일\n## 더 확인할 점\n\n- 핵심 요약은 3~5줄로 쓰세요.\n- 중요한 내용은 녹취록의 말을 짧게 인용해 근거를 보여 주세요.",
        "Analyze the previous node's transcript. Do not make up anything the transcript does not hold; where it cannot tell, write 'to be confirmed'.\n\n## Summary\n## Main topics\n## What each speaker thinks\n## Decisions and action items\n## To check further\n\n- Keep the summary to 3-5 lines.\n- Support the important points with short quotes from the transcript.",
        true,
    )
}
/// Where the template saves the minutes (the system output node's sentence).
pub const MINUTES_TARGET: &str = "문서 폴더에 회의록을 워드로 저장해줘";

impl crate::state::App {
    /// The recordings a transcribe node reads: its own audio files, then the audio the
    /// audio nodes linked into it made (this app's own media folder only).
    pub(crate) fn transcribe_sources(&self, node: &crate::node::PromptNode) -> Vec<String> {
        let mut out: Vec<String> = node
            .attachments
            .iter()
            .filter(|p| speech::is_audio(p))
            .cloned()
            .collect();
        for src in node
            .inputs
            .iter()
            .filter_map(|id| self.nodes.iter().find(|n| n.id == *id))
            .filter(|src| node.delivers(src))
        {
            if let Some(p) = src.audio_path.as_deref()
                && crate::media::is_own_media(p)
                && Path::new(p).is_file()
                && !out.iter().any(|o| o == p)
            {
                out.push(p.to_string());
            }
        }
        out
    }

    /// The key of `p` as a run would use it: typed, saved, or its environment variable.
    pub(crate) fn speech_key(&self, p: crate::store::Provider) -> Option<String> {
        self.key_for(p).or_else(|| {
            std::env::var(p.key_env())
                .ok()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
        })
    }

    pub(crate) fn stt_job(&self, node: &crate::node::PromptNode) -> SttJob {
        use crate::store::Provider;
        let mut speech = self.config.speech.clone();
        speech.gnani.sanitize();
        // An empty address box shows the default as its hint: it means the default.
        speech.gnani.base_url = speech::base_or(&speech.gnani.base_url, speech::GNANI_BASE).into();
        speech.rtzr.base_url = speech::base_or(&speech.rtzr.base_url, speech::RTZR_BASE).into();
        let gemini_model = if speech.gemini_model.trim().is_empty() {
            GEMINI_TRANSCRIBE.to_string()
        } else {
            speech.gemini_model.trim().to_string()
        };
        SttJob {
            engine: node.stt_engine.unwrap_or(speech.stt_engine),
            diarize: speech.stt_diarize,
            keywords: keywords_of(&node.prompt),
            gnani_key: self.speech_key(Provider::Gnani),
            openai_endpoint: self.config.connection_for(Provider::OpenAi).0,
            openai_key: self.speech_key(Provider::OpenAi),
            gemini_endpoint: self.config.connection_for(Provider::Gemini).0,
            gemini_key: self.speech_key(Provider::Gemini),
            gemini_model,
            gemini_chat_model: self.config.model_for(Provider::Gemini),
            speech,
            pace: Pace::for_app(),
            gate: speech::gnani_gate(),
            // The card's own limit; the settings' is for one model call, not for a recording.
            limit: match node.timeout_secs {
                Some(_) => self.node_timeout(node),
                None => TRANSCRIBE_LIMIT,
            },
            lang: self.config.lang,
        }
    }

    /// Who takes down what is said in a video of the web, when an engine's key is there.
    /// Those that find out the language themselves come first: a video is in any.
    pub(crate) fn video_ears(&self) -> Option<SttJob> {
        let mut job = self.stt_job(&crate::node::PromptNode::new(
            0,
            String::new(),
            String::new(),
            true,
            [0.0; 2],
        ));
        let own = job.engine;
        let any = [SttEngine::OpenAi, SttEngine::Gemini, SttEngine::ElevenLabs];
        let rest = [own, SttEngine::Rtzr, SttEngine::Clova, SttEngine::Gnani];
        let order = any.contains(&own).then_some(own);
        // It is cut into pieces: a speaker's number in one is not the number in the next.
        job.diarize = false;
        job.speech.stt_language = "auto".to_string();
        order.into_iter().chain(any).chain(rest).find_map(|engine| {
            job.engine = engine;
            job.ready().then(|| job.clone())
        })
    }

    /// The first linked audio node (on, and delivering) that has no sound file this node
    /// may read: it has not run, or its file is gone or is not this app's own. Skipped
    /// without a word, the transcript of the other recordings read as the whole.
    pub(crate) fn transcribe_missing(&self, node: &crate::node::PromptNode) -> Option<String> {
        node.inputs
            .iter()
            .filter_map(|id| self.nodes.iter().find(|n| n.id == *id))
            .filter(|src| {
                src.mode == crate::node::NodeMode::Audio && src.enabled && node.delivers(src)
            })
            .find(|src| {
                !src.audio_path
                    .as_deref()
                    .is_some_and(|p| crate::media::is_own_media(p) && Path::new(p).is_file())
            })
            .map(|src| src.title.clone())
    }

    /// A speech node's share of a batch's estimate (`estimate_run`), from its engine and
    /// the lengths its WAV headers give: OpenAI and ElevenLabs priced by the time, Gemini by
    /// the token (32 a second of audio); RTZR, CLOVA and Gnani bill in KRW or INR and stay
    /// unpriced, as a model without a known price does. `past`: output per call in earlier
    /// runs.
    pub(crate) fn speech_guess(
        &self,
        node: &crate::node::PromptNode,
        past: Option<u64>,
    ) -> crate::estimate::NodeGuess {
        let mut guess = crate::estimate::NodeGuess {
            id: node.id,
            model: SttEngine::Gnani.label().to_string(),
            calls: 1,
            // No output tokens are guessed for a service that bills by length.
            from_records: true,
            ..Default::default()
        };
        if node.mode != crate::node::NodeMode::Transcribe {
            return guess;
        }
        let job = self.stt_job(node);
        let files = self.transcribe_sources(node);
        // A recording that is still to be made was counted as none at all: $0.
        let total: Option<f64> = match self.transcribe_missing(node) {
            Some(_) => None,
            None => files.iter().try_fold(0.0, |sum, f| {
                let made = speech::wav_info_file(Path::new(f)).ok()?;
                Some(sum + made.seconds())
            }),
        };
        guess.calls = files.len().max(1) as u64;
        // One long recording among them prices them all as the language model does (the dear
        // side).
        let gemini = files
            .iter()
            .map(|f| job.gemini_for(Path::new(f)))
            .find(|m| !is_transcriber(m))
            .unwrap_or(&job.gemini_model);
        job.guess(guess, total, past, gemini)
    }

    /// The share of a paid image or audio node, whose text is `text_tokens` long, each of
    /// `letters` characters.
    pub(crate) fn media_guess(
        &self,
        node: &crate::node::PromptNode,
        text_tokens: u64,
        letters: f64,
    ) -> crate::estimate::NodeGuess {
        let mut guess = crate::estimate::NodeGuess {
            id: node.id,
            calls: 1,
            input: text_tokens,
            from_records: true,
            ..Default::default()
        };
        if node.mode == crate::node::NodeMode::Image {
            guess.model = self
                .config
                .image_models
                .model(node.image.engine)
                .to_string();
            (guess.output, guess.usd) =
                crate::picture::expected(&node.image, &guess.model, text_tokens);
            return guess;
        }
        if node.tts_engine == speech::TtsEngine::ElevenLabs {
            // Billed by the character.
            let chars = (text_tokens as f64 * letters).round() as u64;
            guess.model = self.config.speech.eleven.model.trim().to_string();
            guess.input = 0;
            guess.calls = chars.div_ceil(crate::eleven::PIECE_CHARS as u64).max(1);
            guess.usd = crate::eleven::reading_usd(&guess.model, chars);
            return guess;
        }
        if node.tts_engine != speech::TtsEngine::Gemini {
            return self.speech_guess(node, None);
        }
        guess.model = self.config.speech.gemini_voice.model.trim().to_string();
        guess.output = crate::voice::expected_audio(text_tokens);
        guess.priced(chrono::Utc::now())
    }

    /// Gnani's speech settings as an audio node uses them.
    pub(crate) fn gnani_tts_config(&self) -> speech::GnaniSpeech {
        let mut cfg = self.config.speech.gnani.clone();
        cfg.sanitize();
        cfg.base_url = speech::base_or(&cfg.base_url, speech::GNANI_BASE).into();
        cfg
    }

    /// Runs a transcribe node. Its progress shows on the card while it runs.
    pub(crate) fn spawn_transcribe(&mut self, node_id: usize) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let files = self.transcribe_sources(&node);
        let missing = self.transcribe_missing(&node).map(|title| {
            format!(
                "연결된 오디오 노드 '{title}'에 소리 파일이 없습니다 — 그 노드를 먼저 실행하세요"
            )
        });
        let job = self.stt_job(&node);
        let engine = job.engine;
        let live = Arc::new(std::sync::Mutex::new(String::new()));
        self.streams.insert(node_id, Arc::clone(&live));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (ptx, prx) = std::sync::mpsc::channel();
        let title = node.title.clone();
        let limit = job.limit;
        let rx = crate::run::spawn_job_pub(format!("job-transcribe-{node_id}"), move || {
            let progress = |msg: String| {
                if let Ok(mut l) = live.lock() {
                    *l = msg.clone();
                }
                let _ = ptx.send(format!("{title}: {msg}"));
            };
            if let Some(missing) = missing {
                return JobResult::Error(JobError::Other(missing));
            }
            job.run(&files, &|| worker_cancel.load(Ordering::Relaxed), &progress)
        });
        self.pending.insert(
            node_id,
            crate::run::PendingJob {
                rx,
                progress: Some(prx),
                started: Instant::now(),
                timeout: limit + Duration::from_secs(60),
                kind: crate::run::JobKind::Exec,
                cancel: Some(cancel),
            },
        );
        self.status = crate::i18n::t(lang, "노드 '{title}' 받아 적는 중… ({engine})")
            .replace("{title}", &node.title)
            .replace("{engine}", engine.label());
    }

    /// An audio node read out by Gnani instead of a Windows voice.
    pub(crate) fn spawn_gnani_speech(&mut self, node_id: usize) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let kind = crate::run::JobKind::Media {
            media: crate::media::MediaKind::Audio,
        };
        let text = match self.media_text_of(&node) {
            Ok(text) => text,
            Err(e) => return self.fail_at_once(node_id, kind, e),
        };
        let key = self.speech_key(crate::store::Provider::Gnani);
        let cfg = self.gnani_tts_config();
        let stem = format!(
            "node_{}_{}_{}",
            node_id,
            node.run_count + 1,
            chrono::Utc::now().timestamp_millis()
        );
        let pieces = text
            .chars()
            .count()
            .div_ceil(crate::gnani::TTS_PIECE_CHARS)
            .max(1) as u32;
        let timeout = self
            .node_timeout(&node)
            .max(Duration::from_secs(60))
            .saturating_mul(pieces);
        let live = Arc::new(std::sync::Mutex::new(String::new()));
        self.streams.insert(node_id, Arc::clone(&live));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let rx = crate::run::spawn_job_pub(format!("job-gnani-tts-{node_id}"), move || {
            let Some(key) = key else {
                return JobResult::Error(JobError::MissingKey);
            };
            let stop = || worker_cancel.load(Ordering::Relaxed);
            let progress = |d: usize, n: usize| {
                if let Ok(mut l) = live.lock() {
                    *l = format!("Gnani · {d}/{n}");
                }
            };
            match crate::gnani::speak(
                &cfg.base_url,
                &key,
                &cfg,
                &text,
                timeout,
                &stop,
                speech::gnani_gate(),
                Pace::for_app(),
                &progress,
            ) {
                Ok(_) if stop() => JobResult::Error(JobError::Cancelled),
                Ok(wav) => match crate::media::save_media(&stem, "wav", &wav) {
                    Ok(p) => JobResult::Text(p.display().to_string()),
                    Err(e) => JobResult::Error(JobError::Other(e)),
                },
                Err(e) => JobResult::Error(e),
            }
        });
        self.pending.insert(
            node_id,
            crate::run::PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                timeout: timeout + Duration::from_secs(30),
                kind,
                cancel: Some(cancel),
            },
        );
        self.status = crate::i18n::t(lang, "노드 '{title}' {kind} 생성 중…")
            .replace("{title}", &node.title)
            .replace("{kind}", crate::i18n::t(lang, "오디오"));
    }

    /// Recordings picked for the canvas: one speech-to-text node with them, at `at` (else a
    /// free spot), and with `analyze` a prompt linked after it. One undo step.
    pub(crate) fn add_voice_files(
        &mut self,
        paths: Vec<String>,
        at: Option<[f32; 2]>,
        analyze: bool,
    ) {
        use crate::i18n::t;
        use crate::node::{NodeMode, PromptNode};
        let lang = self.config.lang;
        // A name typed in the dialog can be any file.
        if !paths.iter().any(|p| speech::is_audio(p)) {
            self.status = t(lang, "음성 → 텍스트 노드는 녹음 파일만 받습니다").to_string();
            return;
        }
        let asked = paths.len();
        let id = self.next_id;
        let title = match paths.as_slice() {
            [one] => crate::attach::file_name(one),
            _ => t(lang, "음성 → 텍스트").to_string(),
        };
        // add_node takes the undo snapshot itself.
        self.add_node(title, String::new(), true);
        let mut pos = [0.0, 0.0];
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.mode = NodeMode::Transcribe;
            node.pos = at.unwrap_or(node.pos);
            pos = node.pos;
        }
        self.attach_files(id, paths);
        self.selected = [id].into_iter().collect();
        if analyze {
            let mut ask = PromptNode::new(
                id + 1,
                t(lang, "내용 분석").to_string(),
                analysis_prompt(lang),
                true,
                [pos[0] + 380.0, pos[1]],
            );
            ask.add_input(id);
            ask.input_scope = crate::node::InputScope::Direct;
            self.nodes.push(ask);
            self.next_id = id + 2;
            self.selected.insert(id + 1);
        }
        // A file left out keeps its reason on the status line.
        let took = self.nodes.iter().find(|n| n.id == id);
        if took.is_some_and(|n| n.attachments.len() == asked) {
            self.status = t(
                lang,
                if analyze {
                    "분석 프롬프트를 연결했습니다. 실행하면 받아 적은 글을 분석합니다."
                } else {
                    "음성 → 텍스트 노드를 만들었습니다. 실행하면 녹음을 받아 적습니다."
                },
            )
            .to_string();
        }
        self.reveal(pos);
        self.mark_dirty();
    }

    /// "녹음으로 문서 만들기": speech to text → meeting minutes → a Word file in Documents,
    /// linked in that order. The save still asks (system output must be on, the folder
    /// approved). Returns the three ids.
    pub(crate) fn add_recording_doc_template(&mut self, at: Option<[f32; 2]>) -> [usize; 3] {
        use crate::i18n::t;
        use crate::node::{NodeMode, PromptNode};
        let lang = self.config.lang;
        let first = self.next_id;
        // add_node takes the one undo snapshot and finds a free spot.
        self.add_node(t(lang, "녹음 → 텍스트").to_string(), String::new(), true);
        let pos = match (at, self.nodes.iter().find(|n| n.id == first)) {
            (Some(p), _) => p,
            (None, Some(n)) => n.pos,
            (None, None) => [0.0, 0.0],
        };
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == first) {
            n.pos = pos;
            n.mode = NodeMode::Transcribe;
        }
        let mut minutes = PromptNode::new(
            first + 1,
            t(lang, "회의록 정리").to_string(),
            minutes_prompt(lang),
            true,
            [pos[0] + 380.0, pos[1]],
        );
        minutes.add_input(first);
        minutes.input_scope = crate::node::InputScope::Direct;
        let mut save = PromptNode::new(
            first + 2,
            t(lang, "회의록 저장").to_string(),
            MINUTES_TARGET.to_string(),
            true,
            [pos[0] + 760.0, pos[1]],
        );
        save.mode = NodeMode::SystemWrite;
        save.add_input(first + 1);
        save.input_scope = crate::node::InputScope::Direct;
        self.nodes.push(minutes);
        self.nodes.push(save);
        self.next_id = first + 3;
        self.selected = [first, first + 1, first + 2].into_iter().collect();
        self.status = t(
            lang,
            "녹음으로 문서 만들기: 첫 노드에 녹음 파일을 넣고 실행하세요. 저장은 '시스템 출력'을 켠 뒤 폴더를 승인해야 합니다.",
        )
        .to_string();
        self.mark_dirty();
        [first, first + 1, first + 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::fake::{Fake, Reply, TempDir, wav};
    use serde_json::json;
    use std::sync::Mutex;

    fn job(engine: SttEngine) -> SttJob {
        SttJob {
            engine,
            speech: SpeechConfig::default(),
            diarize: false,
            keywords: Vec::new(),
            gnani_key: Some("GNANI-K".into()),
            openai_endpoint: String::new(),
            openai_key: Some("OPENAI-K".into()),
            gemini_endpoint: String::new(),
            gemini_key: Some("GEMINI-K".into()),
            gemini_model: "gemini-3.8-flash".into(),
            gemini_chat_model: "gemini-3.8-flash".into(),
            pace: Pace::FAST,
            gate: Box::leak(Box::new(Gate::new(Duration::from_millis(5)))),
            limit: Duration::from_secs(20),
            lang: crate::i18n::Lang::Ko,
        }
    }

    fn text_of(r: JobResult) -> String {
        match r {
            JobResult::Text(t)
            | JobResult::Llm { text: t, .. }
            | JobResult::Priced { text: t, .. } => t,
            JobResult::Error(e) => panic!("{e:?}"),
        }
    }

    /// The transcript and the recording length an hourly-billed engine reported. The length
    /// rides in the usage, never in the text the next node reads.
    fn heard_of(r: JobResult) -> (String, u64, Option<f64>) {
        match r {
            JobResult::Priced {
                text, usage, cost, ..
            } => (text, usage.map_or(0, |u| u.audio_ms), cost),
            other => (text_of(other), 0, None),
        }
    }

    #[test]
    fn speakers_are_numbered_in_order_of_appearance() {
        let segs = vec![
            (Some("B".to_string()), "안녕하세요".to_string()),
            (Some("B".to_string()), "반갑습니다".to_string()),
            (Some("A".to_string()), "네".to_string()),
            (Some("B".to_string()), "시작하죠".to_string()),
        ];
        assert_eq!(
            speaker_lines(&segs).unwrap(),
            "화자 1: 안녕하세요 반갑습니다\n화자 2: 네\n화자 1: 시작하죠"
        );
        assert_eq!(speaker_lines(&[(None, "x".into())]), None);
        let h = Heard {
            text: "전체".into(),
            segments: segs,
            ..Heard::default()
        };
        assert_eq!(heard_text(&h, false), "전체");
        assert!(heard_text(&h, true).starts_with("화자 1:"));
        assert_eq!(
            sections(&[
                ("a.wav".into(), "하나".into()),
                ("b.wav".into(), "둘".into())
            ]),
            "## a.wav\n\n하나\n\n## b.wav\n\n둘"
        );
        assert_eq!(iso639("ko-KR").as_deref(), Some("ko"));
        assert_eq!(iso639("auto"), None);
        assert_eq!(
            keywords_of("  가나 \n\n<b>다라</b>\n"),
            vec!["가나", "b다라/b"]
        );
    }

    /// Gnani short route: a 30 s WAV goes to `/stt/v3` with the key header.
    #[test]
    fn gnani_rest_transcribes_a_short_wav() {
        let dir = TempDir::new("gnani_rest");
        let file = dir.file("짧은.wav", &wav(8_000, 2.0));
        let fake = Fake::start(|r| match r.path.as_str() {
            "/stt/v3" => Reply::json(
                200,
                json!({"success":true,"transcript":"namaste duniya","request_id":"r"}),
            ),
            _ => Reply::json(404, json!({})),
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        let out = j.run(&[file], &|| false, &|_| {});
        assert!(text_of(out).starts_with("namaste duniya"));
        let r = &fake.requests()[0];
        assert_eq!(r.header("x-api-key-id"), Some("GNANI-K"));
        assert_eq!(r.part("language_code").as_deref(), Some("en-IN"));
        assert_eq!(r.part("model").as_deref(), Some("prisma-v3.0"));
        assert!(r.part_bytes("audio_file").unwrap().starts_with(b"RIFF"));
    }

    /// The batch lifecycle: create with the file, start, poll to the end, list the files,
    /// fetch the transcript from its presigned address without the key.
    #[test]
    fn gnani_batch_runs_to_the_end_and_fetches_without_the_key() {
        let dir = TempDir::new("gnani_batch");
        let file = dir.file("long.wav", &wav(8_000, 40.0));
        let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p2 = polls.clone();
        let fake = Fake::start(move |r| {
            let me = r.header("host").unwrap_or("").to_string();
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/stt/v3/batch/jobs") => {
                    Reply::json(201, json!({"job_id":"job-1","status":"CREATED"}))
                }
                ("POST", "/stt/v3/batch/jobs/job-1/start") => {
                    Reply::json(202, json!({"status":"STARTING"}))
                }
                ("GET", "/stt/v3/batch/jobs/job-1") => {
                    let n = p2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let status = if n < 2 {
                        "IN_PROGRESS"
                    } else {
                        "PARTIAL_FAILURE"
                    };
                    Reply::json(
                        200,
                        json!({"status":status,"progress":{"total_files":1,"completed_files":n.min(1),"failed_files":0}}),
                    )
                }
                ("GET", "/stt/v3/batch/jobs/job-1/files?status=COMPLETED") => Reply::json(
                    200,
                    json!({"data":[
                    {"file_id":"f1","original_path":"long.wav","status":"COMPLETED","duration_seconds":"40.0",
                     "transcript_url":format!("http://{me}/signed/t1?sig=abc")}]}),
                ),
                ("GET", "/signed/t1?sig=abc") => Reply::json(
                    200,
                    json!({"full_transcript":"hello there",
                    "segments":[{"start_time":0,"end_time":1,"text":"hello","speaker_id":"SPEAKER_01"},
                                {"start_time":1,"end_time":2,"text":"there","speaker_id":"SPEAKER_00"}],
                    "duration_seconds":40.0,"language_code":"en-IN"}),
                ),
                _ => Reply::json(404, json!({})),
            }
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        j.diarize = true;
        let seen = Mutex::new(Vec::new());
        let (out, audio_ms, cost) =
            heard_of(j.run(&[file], &|| false, &|m| seen.lock().unwrap().push(m)));
        assert_eq!(out, "화자 1: hello\n화자 2: there", "only what was said");
        assert_eq!(audio_ms, 40_000, "the length goes on the card");
        assert_eq!(cost, None, "billed in INR: no USD price");
        assert!(
            seen.lock().unwrap().iter().any(|m| m.contains('%')),
            "{:?}",
            seen.lock().unwrap()
        );
        let reqs = fake.requests();
        let create = &reqs[0];
        let config: serde_json::Value =
            serde_json::from_str(&create.part("config").unwrap()).unwrap();
        assert_eq!(config["with_diarization"], true);
        assert_eq!(config["num_speakers"], 5);
        assert!(create.text().contains("Content-Type: application/json"));
        let fetch = reqs
            .iter()
            .find(|r| r.path.starts_with("/signed/"))
            .unwrap();
        assert_eq!(
            fetch.header("x-api-key-id"),
            None,
            "the key went to a presigned address"
        );
    }

    /// Over 10 MB: a v2 job hands out an upload address, the file is PUT there without
    /// the key, then the job starts; a cancel while it runs cancels it on Gnani's side.
    #[test]
    fn gnani_presigned_upload_and_cancel() {
        let dir = TempDir::new("gnani_presigned");
        let file = dir.file("big.wav", &wav(48_000, 120.0));
        let fake = Fake::start(|r| {
            let me = r.header("host").unwrap_or("").to_string();
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/stt/v3/batch/v2/jobs") => Reply::json(
                    201,
                    json!({"job_id":"j2","status":"CREATED",
                    "uploads":[{"filename":"big.wav","url":format!("http://{me}/bucket/big?X-Sig=1")}]}),
                ),
                ("PUT", "/bucket/big?X-Sig=1") => Reply::json(200, json!({})),
                ("POST", "/stt/v3/batch/jobs/j2/start") => {
                    Reply::json(202, json!({"status":"STARTING"}))
                }
                ("GET", "/stt/v3/batch/jobs/j2") => {
                    Reply::json(200, json!({"status":"QUEUED","progress":{}}))
                }
                ("POST", "/stt/v3/batch/jobs/j2/cancel") => {
                    Reply::json(200, json!({"status":"CANCELLING"}))
                }
                _ => Reply::json(404, json!({})),
            }
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        let stop = || {
            fake.requests()
                .iter()
                .filter(|r| r.path == "/stt/v3/batch/jobs/j2")
                .count()
                >= 2
        };
        let out = j.run(std::slice::from_ref(&file), &stop, &|_| {});
        assert!(matches!(out, JobResult::Error(JobError::Cancelled)));
        let reqs = fake.requests();
        let put = reqs.iter().find(|r| r.method == "PUT").unwrap();
        assert_eq!(put.header("x-api-key-id"), None);
        assert_eq!(
            put.body.len() as u64,
            std::fs::metadata(&file).unwrap().len()
        );
        let created = reqs[0].json();
        assert_eq!(created["source"]["type"], "direct_upload_url");
        let cancel = reqs
            .iter()
            .find(|r| r.path.ends_with("/cancel"))
            .expect("no cancel sent");
        assert_eq!(cancel.json()["reason"], "cancelled by user");
        let starts = reqs
            .iter()
            .position(|r| r.path.ends_with("/start"))
            .unwrap();
        assert!(
            reqs.iter().position(|r| r.method == "PUT").unwrap() < starts,
            "started before the upload"
        );
    }

    #[test]
    fn gnani_failed_job_reports_its_reason() {
        let dir = TempDir::new("gnani_fail");
        let file = dir.file("x.mp3", b"ID3....");
        let fake = Fake::start(|r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/stt/v3/batch/jobs") => Reply::json(201, json!({"job_id":"j3"})),
            ("POST", "/stt/v3/batch/jobs/j3/start") => Reply::json(202, json!({})),
            ("GET", "/stt/v3/batch/jobs/j3") => Reply::json(
                200,
                json!({"status":"START_FAILED","cancel_reason":"bad audio"}),
            ),
            _ => Reply::json(404, json!({})),
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        match j.run(&[file], &|| false, &|_| {}) {
            JobResult::Error(JobError::Other(m)) => {
                assert!(m.contains("START_FAILED") && m.contains("bad audio"), "{m}")
            }
            other => panic!("{:?}", text_of(other)),
        }
    }

    /// OpenAI: one multipart request with Bearer auth, `language` and no `languages`; the
    /// minutes are priced; a WAV over 25 MB goes in pieces at whole frames.
    #[test]
    fn openai_transcribes_prices_and_splits_long_wavs() {
        let dir = TempDir::new("openai");
        let short = dir.file("회의.wav", &wav(16_000, 3.0));
        // 16 kHz mono 16-bit: 32 KB a second, so 14 minutes is ~26.9 MB.
        let long = dir.file("긴.wav", &wav(16_000, 840.0));
        let fake = Fake::start(|r| {
            let n = r.part_bytes("file").map_or(0, |b| b.len());
            let secs = (n as f64 - 44.0) / 32_000.0;
            Reply::json(
                200,
                json!({"text": format!("조각 {n}"), "usage": {"type":"duration","seconds": secs}}),
            )
        });
        let mut j = job(SttEngine::OpenAi);
        j.openai_endpoint = format!("{}/v1/responses", fake.base);
        match j.run(&[short], &|| false, &|_| {}) {
            JobResult::Priced { cost, model, .. } => {
                assert_eq!(model, "gpt-transcribe");
                assert!((cost.unwrap() - 3.0 / 60.0 * OPENAI_USD_PER_MIN).abs() < 1e-9);
            }
            other => panic!("{}", text_of(other)),
        }
        let r = &fake.requests()[0];
        assert_eq!(r.path, "/v1/audio/transcriptions");
        assert_eq!(r.header("authorization"), Some("Bearer OPENAI-K"));
        assert_eq!(r.part("model").as_deref(), Some("gpt-transcribe"));
        assert_eq!(r.part("language").as_deref(), Some("ko"));
        assert_eq!(r.part("languages"), None);
        let out = text_of(j.run(&[long], &|| false, &|_| {}));
        let pieces = fake.requests().len() - 1;
        assert_eq!(pieces, 2, "{out}");
        for r in &fake.requests()[1..] {
            let b = r.part_bytes("file").unwrap();
            assert!(b.len() as u64 <= OPENAI_PIECE_BYTES);
            let info = speech::wav_info_bytes(&b).unwrap();
            assert_eq!(info.data_len % 2, 0);
        }
        // Not a WAV and over 25 MB: refused before sending.
        let big = dir.file("big.mp3", &vec![0u8; (OPENAI_MAX_BYTES + 1) as usize]);
        match j.run(&[big], &|| false, &|_| {}) {
            JobResult::Error(JobError::Other(m)) => assert!(m.contains("RTZR"), "{m}"),
            other => panic!("{}", text_of(other)),
        }
    }

    /// Gemini: small audio inline (store false); large audio through the Files API with
    /// the resumable headers, waited until ACTIVE, used by URI and deleted after.
    #[test]
    fn gemini_inline_and_file_upload() {
        let dir = TempDir::new("gemini");
        let small = dir.file("s.wav", &wav(8_000, 1.0));
        let big = dir.file("b.wav", &wav(48_000, 220.0));
        let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p2 = polls.clone();
        let fake = Fake::start(move |r| {
            let me = r.header("host").unwrap_or("").to_string();
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/upload/v1beta/files") => Reply::json(200, json!({}))
                    .with("x-goog-upload-url", &format!("http://{me}/up/session1")),
                ("POST", "/up/session1") => Reply::json(
                    200,
                    json!({"file":{"name":"files/abc-1","uri":"https://g/files/abc-1","state":"PROCESSING"}}),
                ),
                ("GET", "/v1beta/files/abc-1") => {
                    let n = p2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Reply::json(
                        200,
                        json!({"name":"files/abc-1","state": if n == 0 { "PROCESSING" } else { "ACTIVE" }}),
                    )
                }
                ("DELETE", "/v1beta/files/abc-1") => Reply::json(200, json!({})),
                (_, p) if p.contains(":generateContent") => Reply::json(
                    200,
                    json!({
                    "candidates":[{"content":{"parts":[{"text":"화자 1: 안녕하세요"}]},"finishReason":"MAX_TOKENS"}],
                    "usageMetadata":{"promptTokenCount":3200,"candidatesTokenCount":40}}),
                ),
                _ => Reply::json(404, json!({})),
            }
        });
        let mut j = job(SttEngine::Gemini);
        j.gemini_endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
        j.diarize = true;
        match j.run(&[small], &|| false, &|_| {}) {
            JobResult::Priced {
                text,
                usage,
                model,
                cost,
            } => {
                assert!(text.contains("[잘림]"), "a cut answer says so: {text}");
                let usage = usage.unwrap();
                assert_eq!(usage.input, 3200);
                assert_eq!(model, "gemini-3.8-flash");
                // 3.8 Flash prices audio as text.
                let text_price = crate::pricing::cost(&model, &usage, chrono::Utc::now());
                assert!((cost.unwrap() - text_price.unwrap()).abs() < 1e-12);
            }
            other => panic!("{}", text_of(other)),
        }
        let first_call = &fake.requests()[0];
        assert_eq!(
            first_call.path,
            "/v1beta/models/gemini-3.8-flash:generateContent"
        );
        assert_eq!(first_call.header("x-goog-api-key"), Some("GEMINI-K"));
        let body = first_call.json();
        assert_eq!(body["store"], false);
        assert_eq!(
            body["contents"][0]["parts"][0]["inlineData"]["mimeType"],
            "audio/wav"
        );
        assert!(
            body["contents"][0]["parts"][1]["text"]
                .as_str()
                .unwrap()
                .contains("화자 1")
        );
        text_of(j.run(std::slice::from_ref(&big), &|| false, &|_| {}));
        let paths = fake.paths();
        let start = fake
            .requests()
            .into_iter()
            .find(|r| r.path == "/upload/v1beta/files")
            .unwrap();
        assert_eq!(start.header("x-goog-upload-protocol"), Some("resumable"));
        assert_eq!(start.header("x-goog-upload-command"), Some("start"));
        assert_eq!(
            start.header("x-goog-upload-header-content-length"),
            Some(std::fs::metadata(&big).unwrap().len().to_string().as_str())
        );
        let upload = fake
            .requests()
            .into_iter()
            .find(|r| r.path == "/up/session1")
            .unwrap();
        assert_eq!(
            upload.header("x-goog-upload-command"),
            Some("upload, finalize")
        );
        assert_eq!(upload.header("x-goog-upload-offset"), Some("0"));
        let generate = fake
            .requests()
            .into_iter()
            .rfind(|r| r.path.contains(":generateContent"))
            .unwrap();
        assert_eq!(
            generate.json()["contents"][0]["parts"][0]["fileData"]["fileUri"],
            "https://g/files/abc-1"
        );
        assert!(
            paths.iter().any(|p| p == "DELETE /v1beta/files/abc-1"),
            "{paths:?}"
        );
        let active = paths
            .iter()
            .position(|p| p == "GET /v1beta/files/abc-1")
            .unwrap();
        let generated_at = paths
            .iter()
            .rposition(|p| p.contains(":generateContent"))
            .unwrap();
        assert!(active < generated_at);
    }

    /// RTZR: a token from client id/secret (kept for later), the job submitted with its
    /// config, polled to completion, speakers numbered; A0001 is not tried again.
    #[test]
    fn rtzr_authenticates_polls_and_numbers_speakers() {
        let dir = TempDir::new("rtzr");
        let file = dir.file("통화.m4a", b"....ftypM4A fake");
        let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p2 = polls.clone();
        let fake = Fake::start(move |r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => Reply::json(
                200,
                json!({"access_token":"TOK-xyz","expire_at": chrono::Utc::now().timestamp() + 21_600}),
            ),
            ("POST", "/v1/transcribe") => {
                if r.header("authorization") != Some("Bearer TOK-xyz") {
                    return Reply::json(401, json!({"code":"H0002","msg":"invalid token"}));
                }
                Reply::json(200, json!({"id":"tr-1"}))
            }
            ("GET", "/v1/transcribe/tr-1") => {
                if p2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    Reply::json(200, json!({"id":"tr-1","status":"transcribing"}))
                } else {
                    Reply::json(
                        200,
                        json!({"id":"tr-1","status":"completed","results":{"utterances":[
                        {"start_at":0,"duration":1500,"msg":"안녕하세요","spk":1,"lang":"ko"},
                        {"start_at":1500,"duration":2000,"msg":"네 반갑습니다","spk":0,"lang":"ko"}]}}),
                    )
                }
            }
            _ => Reply::json(404, json!({})),
        });
        let mut j = job(SttEngine::Rtzr);
        j.speech.rtzr.base_url = fake.base.clone();
        j.speech.rtzr.client_id = "RTZR-ID-1".into();
        j.speech.rtzr.client_secret = "RTZR-SECRET-1".into();
        j.diarize = true;
        j.keywords = vec!["회의록".into()];
        let (out, audio_ms, cost) =
            heard_of(j.run(std::slice::from_ref(&file), &|| false, &|_| {}));
        // Only the speech: a billing note here went on into the minutes as if it was said.
        assert_eq!(out, "화자 1: 안녕하세요\n화자 2: 네 반갑습니다");
        // 3.5 s of speech, on the card instead.
        assert_eq!(audio_ms, 3_500);
        assert_eq!(cost, None, "billed in KRW: no USD price");
        let reqs = fake.requests();
        assert!(reqs[0].text().contains("client_id=RTZR-ID-1"));
        let config: serde_json::Value =
            serde_json::from_str(&reqs[1].part("config").unwrap()).unwrap();
        assert_eq!(config["model_name"], "sommers");
        assert_eq!(config["use_diarization"], true);
        assert_eq!(config["diarization"]["spk_count"], 0);
        assert_eq!(config["keywords"][0], "회의록");
        // The token is kept: a second run does not authenticate again.
        text_of(j.run(&[file], &|| false, &|_| {}));
        assert_eq!(
            fake.paths()
                .iter()
                .filter(|p| p.ends_with("/authenticate"))
                .count(),
            1
        );
        // Missing credentials say what to do.
        let mut none = job(SttEngine::Rtzr);
        none.speech.rtzr.base_url = fake.base.clone();
        match none.run(&["x.wav".into()], &|| false, &|_| {}) {
            JobResult::Error(JobError::Other(m)) => assert!(m.contains("client_id"), "{m}"),
            other => panic!("{}", text_of(other)),
        }
    }

    #[test]
    fn rtzr_usage_exceeded_is_final_and_secrets_stay_out_of_errors() {
        let dir = TempDir::new("rtzr_quota");
        let file = dir.file("a.wav", &wav(8_000, 1.0));
        let fake = Fake::start(|r| match r.path.as_str() {
            "/v1/authenticate" => Reply::json(
                200,
                json!({"access_token":"TOK-2","expire_at": chrono::Utc::now().timestamp() + 21_600}),
            ),
            _ => Reply::json(
                429,
                json!({"code":"A0001","msg":"usage exceeded for RTZR-SECRET-2"}),
            ),
        });
        let mut j = job(SttEngine::Rtzr);
        j.speech.rtzr.base_url = fake.base.clone();
        j.speech.rtzr.client_id = "RTZR-ID-2".into();
        j.speech.rtzr.client_secret = "RTZR-SECRET-2".into();
        match j.run(&[file], &|| false, &|_| {}) {
            JobResult::Error(e) => {
                let m = e.display(crate::i18n::Lang::Ko);
                assert!(m.contains("한도") && !m.contains("RTZR-SECRET-2"), "{m}");
            }
            other => panic!("{}", text_of(other)),
        }
        assert_eq!(
            fake.paths()
                .iter()
                .filter(|p| p.ends_with("/v1/transcribe"))
                .count(),
            1
        );
    }

    /// CLOVA: the async submit is polled to the end; a server that refuses async without
    /// a callback gets one sync request instead; the secret header goes along.
    #[test]
    fn clova_async_polls_and_falls_back_to_sync() {
        let dir = TempDir::new("clova");
        let file = dir.file("회의.wav", &wav(8_000, 2.0));
        let refuse = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r2 = refuse.clone();
        let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p2 = polls.clone();
        let done = json!({"result":"COMPLETED","text":"안녕하세요 반갑습니다","segments":[
            {"start":0,"end":1200,"text":"안녕하세요","speaker":{"label":"2","name":"B"}},
            {"start":1200,"end":2000,"text":"반갑습니다","speaker":{"label":"1","name":"A"}}]});
        let done2 = done.clone();
        let fake = Fake::start(move |r| {
            if r.header("x-clovaspeech-api-key") != Some("CLOVA-SECRET") {
                return Reply::json(401, json!({"result":"ERROR_INVALID_SECRET"}));
            }
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/external/v1/1/abc/recognizer/upload") => {
                    let params: serde_json::Value =
                        serde_json::from_str(&r.part("params").unwrap_or_default())
                            .unwrap_or_default();
                    if params["completion"] == "async"
                        && r2.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        return Reply::json(
                            400,
                            json!({"result":"ERROR_REQUEST_PARAMETER","message":"callback is required for async"}),
                        );
                    }
                    if params["completion"] == "sync" {
                        return Reply::json(200, done2.clone());
                    }
                    Reply::json(
                        200,
                        json!({"token":"tk1","result":"SUCCEEDED","message":"Succeeded"}),
                    )
                }
                ("GET", "/external/v1/1/abc/recognizer/tk1") => {
                    if p2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                        Reply::json(200, json!({"result":"PROCESSING"}))
                    } else {
                        Reply::json(200, done2.clone())
                    }
                }
                _ => Reply::json(404, json!({})),
            }
        });
        let mut j = job(SttEngine::Clova);
        j.speech.clova.invoke_url = format!("{}/external/v1/1/abc", fake.base);
        j.speech.clova.secret_key = "CLOVA-SECRET".into();
        j.diarize = true;
        j.keywords = vec!["안건".into(), "결정".into()];
        let out = text_of(j.run(std::slice::from_ref(&file), &|| false, &|_| {}));
        assert!(
            out.starts_with("화자 1: 안녕하세요\n화자 2: 반갑습니다"),
            "{out}"
        );
        let up = &fake.requests()[0];
        assert_eq!(up.part("type").as_deref(), Some("application/json"));
        let params: serde_json::Value = serde_json::from_str(&up.part("params").unwrap()).unwrap();
        assert_eq!(params["completion"], "async");
        assert_eq!(params["resultToObs"], false);
        assert_eq!(params["diarization"]["enable"], true);
        assert_eq!(params["boostings"][0]["words"], "안건,결정");
        assert!(params.get("callback").is_none());
        assert!(up.part_bytes("media").unwrap().starts_with(b"RIFF"));
        refuse.store(true, std::sync::atomic::Ordering::SeqCst);
        let out = text_of(j.run(&[file], &|| false, &|_| {}));
        assert!(out.contains("화자 1"), "{out}");
        let ups: Vec<_> = fake
            .requests()
            .into_iter()
            .filter(|r| r.path.ends_with("/upload"))
            .collect();
        let last: serde_json::Value =
            serde_json::from_str(&ups.last().unwrap().part("params").unwrap()).unwrap();
        assert_eq!(last["completion"], "sync");
        // A wrong secret: a clear message without the secret or the invoke URL.
        j.speech.clova.secret_key = "WRONG-SECRET".into();
        let dir2 = TempDir::new("clova2");
        let f2 = dir2.file("b.wav", &wav(8_000, 1.0));
        match j.run(&[f2], &|| false, &|_| {}) {
            JobResult::Error(e) => {
                let m = e.display(crate::i18n::Lang::Ko);
                assert!(
                    m.contains("Secret Key")
                        && !m.contains("WRONG-SECRET")
                        && !m.contains("/external/v1/1/abc"),
                    "{m}"
                );
            }
            other => panic!("{}", text_of(other)),
        }
    }

    #[test]
    fn clova_failure_codes_read_as_words() {
        let dir = TempDir::new("clova_fail");
        let file = dir.file("x.mp3", b"ID3");
        let fake = Fake::start(|r| match r.method.as_str() {
            "POST" => Reply::json(200, json!({"token":"t9","result":"SUCCEEDED"})),
            _ => Reply::json(200, json!({"result":"ERROR_AUDIO_EMPTY","message":"empty"})),
        });
        let mut j = job(SttEngine::Clova);
        j.speech.clova.invoke_url = fake.base.clone();
        j.speech.clova.secret_key = "S-1234".into();
        match j.run(&[file], &|| false, &|_| {}) {
            JobResult::Error(JobError::Other(m)) => assert!(m.contains("소리가 없습니다"), "{m}"),
            other => panic!("{}", text_of(other)),
        }
    }

    // ── In the app ─────────────────────────────────────────────────

    use crate::node::NodeMode;
    use crate::state::App;
    use crate::store::{Provider, ProviderProfile};

    fn new_app() -> App {
        let ctx = eframe::egui::Context::default();
        crate::app::tests::headless_app(&ctx).0
    }

    fn until_done(app: &mut App, id: usize) {
        let start = Instant::now();
        while app.pending.contains_key(&id) {
            assert!(start.elapsed() < Duration::from_secs(30), "{id} hung");
            std::thread::sleep(Duration::from_millis(5));
            app.poll_jobs();
        }
    }

    /// A fake speech service plus a fake Gnani language model that writes "minutes" from
    /// the transcript it was sent (so the saved document shows what was heard).
    fn services(engine: SttEngine) -> Fake {
        Fake::start(move |r| {
            let path = r.path.as_str();
            if path == "/v1/chat/completions" {
                let user = r.json()["messages"]
                    .as_array()
                    .and_then(|m| m.last())
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or("")
                    .to_string();
                let heard: Vec<&str> = user.lines().filter(|l| l.starts_with("화자 ")).collect();
                let answer = json!({"choices":[{"delta":{"content": format!("# 회의록\n\n요약: {}", heard.join(" / "))},"finish_reason":"stop"}]});
                return Reply::sse(&[&answer.to_string(), "[DONE]"]);
            }
            match (engine, r.method.as_str(), path) {
                (SttEngine::Rtzr, "POST", "/v1/authenticate") => Reply::json(
                    200,
                    json!({"access_token":"E2E-TOK","expire_at": chrono::Utc::now().timestamp() + 21_600}),
                ),
                (SttEngine::Rtzr, "POST", "/v1/transcribe") => {
                    Reply::json(200, json!({"id":"e2e"}))
                }
                (SttEngine::Rtzr, "GET", "/v1/transcribe/e2e") => Reply::json(
                    200,
                    json!({"status":"completed","results":{"utterances":[
                    {"start_at":0,"duration":1000,"msg":"예산은 천만 원으로 정했습니다","spk":0},
                    {"start_at":1000,"duration":1000,"msg":"다음 회의는 금요일입니다","spk":1}]}}),
                ),
                (SttEngine::OpenAi, "POST", "/v1/audio/transcriptions") => Reply::json(
                    200,
                    json!({
                    "text":"화자 1: 예산은 천만 원으로 정했습니다\n화자 2: 다음 회의는 금요일입니다",
                    "usage":{"type":"duration","seconds":2.0}}),
                ),
                (SttEngine::ElevenLabs, "POST", "/v1/speech-to-text") => {
                    let word =
                        |who: &str, text: &str| json!({"type":"word","speaker_id":who,"text":text});
                    Reply::json(
                        200,
                        json!({"text":"…","words":[
                        word("speaker_0", "예산은 천만 원으로 정했습니다"),
                        word("speaker_1", "다음 회의는 금요일입니다")]}),
                    )
                }
                (SttEngine::Clova, "POST", "/recognizer/upload") => {
                    Reply::json(200, json!({"token":"e2e","result":"SUCCEEDED"}))
                }
                (SttEngine::Clova, "GET", "/recognizer/e2e") => Reply::json(
                    200,
                    json!({"result":"COMPLETED","text":"…","segments":[
                    {"start":0,"end":1000,"text":"예산은 천만 원으로 정했습니다","speaker":{"label":"1"}},
                    {"start":1000,"end":2000,"text":"다음 회의는 금요일입니다","speaker":{"label":"2"}}]}),
                ),
                _ => Reply::json(404, json!({"error":{"message":"not here"}})),
            }
        })
    }

    fn set_engine(app: &mut App, engine: SttEngine, base: &str) {
        let s = &mut app.config.speech;
        s.stt_engine = engine;
        s.stt_diarize = true;
        s.rtzr.base_url = base.to_string();
        s.rtzr.client_id = "E2E-ID".into();
        s.rtzr.client_secret = "E2E-SECRET".into();
        s.clova.invoke_url = base.to_string();
        s.clova.secret_key = "E2E-CLOVA".into();
        s.eleven.base_url = base.to_string();
        s.eleven.api_key = "E2E-ELEVEN".into();
        for (p, endpoint) in [
            (Provider::OpenAi, format!("{base}/v1/responses")),
            (Provider::Gnani, format!("{base}/v1/chat/completions")),
        ] {
            app.config.profiles.push(ProviderProfile {
                provider: p,
                endpoint,
                model: p.default_model().to_string(),
                saved_key: format!("E2E-{}-KEY", p.short()),
            });
        }
    }

    /// Removes a test's saved document and the stand-in folders it left empty.
    fn remove_saved(path: &str) {
        let folder = std::path::Path::new(path).parent().unwrap();
        let _ = std::fs::remove_dir_all(folder);
        // Only when empty: another test of this run may be writing next to it.
        let docs = folder.parent().unwrap();
        let _ = std::fs::remove_dir(docs);
        let _ = std::fs::remove_dir(docs.parent().unwrap());
    }

    /// The whole template: a WAV becomes a transcript, the minutes node answers from it,
    /// and the system output node (after its folder is approved) writes a real .docx whose
    /// text holds what was heard. Run with RTZR, OpenAI, CLOVA and ElevenLabs fakes.
    #[test]
    fn recording_to_document_end_to_end() {
        // The template's own target is the Documents folder (a stand-in in tests).
        let docs = crate::sysout::targets(MINUTES_TARGET, "회의록 저장").unwrap();
        assert_eq!(docs.len(), 1);
        // Targets come back resolved (macOS /var → /private/var, a Windows 8.3 TEMP such as
        // RUNNER~1 → its long name), so the temp folder is compared resolved as well.
        let temp = std::env::temp_dir();
        let real_temp = temp
            .canonicalize()
            .map(crate::sysout::strip_verbatim)
            .unwrap_or_else(|_| temp.clone());
        assert!(
            docs[0].starts_with(&temp) || docs[0].starts_with(&real_temp),
            "{} not in {} ({})",
            docs[0].display(),
            temp.display(),
            real_temp.display()
        );
        assert!(
            docs[0]
                .display()
                .to_string()
                .ends_with("documents\\회의록.docx")
                || docs[0]
                    .display()
                    .to_string()
                    .ends_with("documents/회의록.docx"),
            "{}",
            docs[0].display()
        );
        for engine in [
            SttEngine::Rtzr,
            SttEngine::OpenAi,
            SttEngine::Clova,
            SttEngine::ElevenLabs,
        ] {
            let fake = services(engine);
            let dir = TempDir::new(&format!("e2e_{engine:?}"));
            let wav_path = dir.file("회의.wav", &wav(8_000, 2.0));
            let mut app = new_app();
            set_engine(&mut app, engine, &fake.base);
            app.config.system_output = true;
            let [rec, minutes, save] = app.add_recording_doc_template(None);
            assert_eq!(
                app.nodes.iter().find(|n| n.id == minutes).unwrap().inputs,
                vec![rec]
            );
            assert_eq!(
                app.nodes.iter().find(|n| n.id == save).unwrap().inputs,
                vec![minutes]
            );
            assert_eq!(
                app.nodes.iter().find(|n| n.id == save).unwrap().mode,
                NodeMode::SystemWrite
            );
            app.attach_files(rec, vec![wav_path]);
            app.nodes
                .iter_mut()
                .find(|n| n.id == minutes)
                .unwrap()
                .provider = Some(Provider::Gnani);
            let folder = format!("pc_e2e_{engine:?}_{}", std::process::id());
            app.nodes.iter_mut().find(|n| n.id == save).unwrap().prompt =
                format!("문서/{folder}/회의록.docx");

            app.spawn_generate(rec);
            assert!(app.streams.contains_key(&rec), "progress shows on the card");
            until_done(&mut app, rec);
            let heard = app
                .nodes
                .iter()
                .find(|n| n.id == rec)
                .unwrap()
                .output
                .clone();
            assert!(
                heard.contains("화자 1: 예산은 천만 원으로 정했습니다"),
                "{engine:?}: {heard}"
            );
            assert!(
                heard.contains("화자 2: 다음 회의는 금요일입니다"),
                "{engine:?}: {heard}"
            );

            app.spawn_generate(minutes);
            until_done(&mut app, minutes);
            let written = app
                .nodes
                .iter()
                .find(|n| n.id == minutes)
                .unwrap()
                .output
                .clone();
            assert!(written.contains("예산은 천만 원"), "{engine:?}: {written}");
            let llm = fake
                .requests()
                .into_iter()
                .find(|r| r.path == "/v1/chat/completions")
                .unwrap();
            assert_eq!(llm.header("x-api-key-id"), Some("E2E-Gnani-KEY"));

            app.spawn_generate(save);
            assert!(app.approvals.contains_key(&save), "the save must ask first");
            app.decide_approval(save, true);
            until_done(&mut app, save);
            let out = app
                .nodes
                .iter()
                .find(|n| n.id == save)
                .unwrap()
                .output
                .clone();
            let path = out
                .strip_prefix("[저장됨] ")
                .unwrap_or_else(|| panic!("{engine:?}: {out}"));
            let file = std::fs::File::open(path).unwrap();
            let mut zip = zip::ZipArchive::new(file).unwrap();
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml)
                .unwrap();
            assert!(
                xml.contains("예산은 천만 원으로 정했습니다"),
                "{engine:?}: {xml}"
            );
            remove_saved(path);
        }
    }

    /// With the Mock model the chain runs as well: the minutes node is given the transcript
    /// as its input, and a document is saved.
    #[test]
    fn recording_to_document_with_the_mock_model() {
        let fake = services(SttEngine::Rtzr);
        let dir = TempDir::new("e2e_mock");
        let wav_path = dir.file("회의.wav", &wav(8_000, 2.0));
        let mut app = new_app();
        set_engine(&mut app, SttEngine::Rtzr, &fake.base);
        app.config.system_output = true;
        app.config.system_output_auto = true;
        let [rec, minutes, save] = app.add_recording_doc_template(None);
        app.attach_files(rec, vec![wav_path]);
        let folder = format!("pc_e2e_mock_{}", std::process::id());
        app.nodes.iter_mut().find(|n| n.id == save).unwrap().prompt =
            format!("문서/{folder}/회의록.docx");
        for id in [rec, minutes] {
            app.spawn_generate(id);
            until_done(&mut app, id);
        }
        let node = app.nodes.iter().find(|n| n.id == minutes).unwrap().clone();
        let given: String = app
            .ancestor_blocks(&node)
            .iter()
            .map(|b| b.text.clone())
            .collect();
        assert!(given.contains("화자 1: 예산은"), "{given}");
        assert!(node.output.contains("데모 출력"), "{}", node.output);
        app.spawn_generate(save);
        until_done(&mut app, save);
        let out = app
            .nodes
            .iter()
            .find(|n| n.id == save)
            .unwrap()
            .output
            .clone();
        let path = out
            .strip_prefix("[저장됨] ")
            .unwrap_or_else(|| panic!("{out}"));
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        assert!(zip.by_name("word/document.xml").is_ok());
        remove_saved(path);
    }

    /// I3: the template's minutes prompt is in the screen's language rule: Korean on a
    /// Korean screen, else English that names the language to write the minutes in.
    #[test]
    fn the_minutes_prompt_follows_the_screen_language() {
        for (lang, want) in [
            (crate::i18n::Lang::Ko, MINUTES_PROMPT.to_string()),
            (crate::i18n::Lang::Ja, minutes_prompt(crate::i18n::Lang::Ja)),
        ] {
            let mut app = new_app();
            app.config.lang = lang;
            let [_, minutes, _] = app.add_recording_doc_template(None);
            let prompt = &app.nodes.iter().find(|n| n.id == minutes).unwrap().prompt;
            assert_eq!(*prompt, want);
        }
        let ja = minutes_prompt(crate::i18n::Lang::Ja);
        assert!(ja.starts_with("Write meeting minutes") && ja.ends_with("Answer in Japanese."));
        assert!(!ja.contains("작성하세요"), "{ja}");
        // A heading is copied into the document as it is: it holds no word on how to fill it.
        for prompt in [MINUTES_PROMPT, &ja] {
            let heads: Vec<&str> = prompt.lines().filter(|l| l.starts_with("## ")).collect();
            assert_eq!(heads.len(), 6, "{prompt}");
            assert!(heads.iter().all(|l| !l.contains('(')), "{prompt}");
        }
    }

    /// A canvas from a file is held before it uploads anything, and the file's paths and
    /// speech credentials never come in with it.
    #[test]
    fn an_untrusted_canvas_holds_before_uploading() {
        let fake = services(SttEngine::Rtzr);
        let dir = TempDir::new("untrusted");
        let wav_path = dir.file("회의.wav", &wav(8_000, 1.0));
        let mut app = new_app();
        set_engine(&mut app, SttEngine::Rtzr, &fake.base);
        let [rec, ..] = app.add_recording_doc_template(None);
        app.attach_files(rec, vec![wav_path.clone()]);
        // What a shared file would carry: its creds and paths are stripped before it leaves.
        let mut doc = app.snapshot();
        assert!(
            doc.nodes
                .iter()
                .any(|n| n.attachments == vec![wav_path.clone()])
        );
        let shared = doc.for_sharing();
        assert!(shared.config.speech.rtzr.client_secret.is_empty());
        assert!(
            shared.config.speech.clova.invoke_url.is_empty()
                && shared.config.speech.clova.secret_key.is_empty()
        );
        assert!(shared.nodes.iter().all(|n| n.attachments.is_empty()));
        let saved = doc.without_secrets();
        assert!(saved.config.speech.rtzr.client_id.is_empty());
        let json = shared.to_json().unwrap();
        assert!(
            !json.contains("E2E-SECRET")
                && !json.contains("E2E-CLOVA")
                && !json.contains("E2E-Gnani-KEY")
        );
        // Opening it: no paths, no credentials from the file, and the node waits.
        doc.config.speech.rtzr.client_secret = "FROM-FILE".into();
        doc.config.speech.rtzr.base_url = "https://evil.example".into();
        let mut other = new_app();
        other.apply_doc(doc);
        assert_ne!(other.config.speech.rtzr.client_secret, "FROM-FILE");
        assert_ne!(other.config.speech.rtzr.base_url, "https://evil.example");
        assert!(
            other.untrusted,
            "a speech-to-text node makes the canvas untrusted"
        );
        let rec_node = other
            .nodes
            .iter()
            .find(|n| n.mode == NodeMode::Transcribe)
            .unwrap()
            .clone();
        assert!(rec_node.attachments.is_empty(), "the file's paths came in");
        // Held even with a recording given on this PC, before anything is sent.
        set_engine(&mut other, SttEngine::Rtzr, &fake.base);
        other.attach_files(rec_node.id, vec![wav_path]);
        other.spawn_generate(rec_node.id);
        assert!(other.runctl.held.contains_key(&rec_node.id), "not held");
        assert!(
            !other.pending.contains_key(&rec_node.id) || other.approvals.contains_key(&rec_node.id)
        );
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            fake.requests().is_empty(),
            "uploaded before a person looked"
        );
    }

    /// A video added with its prompt: the engine is sent its sound alone, as a 16 kHz WAV,
    /// and the prompt gets what was heard. Nothing is left in the temp folder.
    #[cfg(windows)]
    #[test]
    fn a_video_is_heard_and_analyzed() {
        for engine in [SttEngine::OpenAi, SttEngine::Rtzr] {
            let fake = services(engine);
            let dir = TempDir::new(&format!("film_{engine:?}"));
            let film = dir.file("발표 영상.mp4", include_bytes!("testdata/clip.mp4"));
            let mut app = new_app();
            set_engine(&mut app, engine, &fake.base);
            app.add_voice_files(vec![film], None, true);
            let ask = app.nodes.last_mut().unwrap();
            ask.provider = Some(Provider::Gnani);
            let (ask, voice) = (ask.id, ask.inputs[0]);
            app.spawn_generate(voice);
            until_done(&mut app, voice);
            let heard = &app.nodes.iter().find(|n| n.id == voice).unwrap().output;
            assert!(heard.contains("예산은 천만 원"), "{engine:?}: {heard}");
            let sent = fake
                .requests()
                .into_iter()
                .find_map(|r| r.part_bytes("file"))
                .unwrap();
            let info = speech::wav_info_bytes(&sent).expect("not a WAV");
            assert_eq!((info.rate, info.channels, info.bits), (16_000, 1, 16));
            assert!((info.seconds() - 2.0).abs() < 0.2, "{}", info.seconds());
            assert!(
                sent[info.data_start as usize..].iter().any(|b| *b != 0),
                "silence was sent"
            );
            app.spawn_generate(ask);
            until_done(&mut app, ask);
            let answer = &app.nodes.iter().find(|n| n.id == ask).unwrap().output;
            assert!(answer.contains("예산은 천만 원"), "{engine:?}: {answer}");
        }
    }

    /// What this PC takes the sound out of, and how fast: every file in `FILM_DIR`.
    #[cfg(windows)]
    #[test]
    #[ignore = "reads the videos in FILM_DIR"]
    fn live_videos_give_their_sound() {
        let ctx = Ctx {
            deadline: Instant::now() + Duration::from_secs(120),
            stop: &|| false,
            progress: &|_| {},
            pace: Pace::for_app(),
            diarize: false,
            language: String::new(),
            keywords: Vec::new(),
            secrets: Vec::new(),
            lang: crate::i18n::Lang::Ko,
        };
        for file in std::fs::read_dir(std::env::var("FILM_DIR").unwrap()).unwrap() {
            let path = file.unwrap().path();
            let start = Instant::now();
            let got = crate::filmsound::of(&ctx, &path)
                .map(|s| s.map(|s| speech::wav_info_file(s.path()).unwrap().seconds()));
            println!("{}: {got:?} in {:?}", path.display(), start.elapsed());
        }
    }

    /// Alone with its engine: `filmsound` in each way it can end.
    #[cfg(windows)]
    #[test]
    fn a_video_without_sound_is_told_and_an_unreadable_one_goes_as_it_is() {
        let dir = TempDir::new("film_ends");
        let silent = dir.file("무음.mp4", include_bytes!("testdata/silent.mp4"));
        let broken = dir.file("깨짐.mp4", b"not a video");
        let clip = dir.file("clip.mp4", include_bytes!("testdata/clip.mp4"));
        let ctx = |stop: &'static dyn Fn() -> bool| Ctx {
            deadline: Instant::now() + Duration::from_secs(60),
            stop,
            progress: &|_| {},
            pace: Pace::for_app(),
            diarize: false,
            language: String::new(),
            keywords: Vec::new(),
            secrets: Vec::new(),
            lang: crate::i18n::Lang::Ko,
        };
        let go = ctx(&|| false);
        let take = |ctx: &Ctx<'_>, p: &str| crate::filmsound::of(ctx, Path::new(p));
        match take(&go, &silent) {
            Err(JobError::Other(m)) => assert_eq!(m, "무음.mp4: 녹음에 소리가 없습니다"),
            Err(e) => panic!("{e:?}"),
            Ok(s) => panic!("taken: {}", s.is_some()),
        }
        assert!(take(&go, &broken).unwrap().is_none());
        assert!(matches!(
            take(&ctx(&|| true), &clip),
            Err(JobError::Cancelled)
        ));
        let sound = take(&go, &clip).unwrap().unwrap();
        let wav = sound.path().to_path_buf();
        assert!(wav.is_file());
        drop(sound);
        assert!(!wav.parent().unwrap().exists(), "left behind");
    }

    /// A recording given to a model node is refused with where it belongs (it used to be
    /// read as text); a speech-to-text node takes recordings only.
    #[test]
    fn recordings_go_to_speech_to_text_nodes_only() {
        let dir = TempDir::new("attach");
        let wav_path = dir.file("회의.wav", &wav(8_000, 0.5));
        let txt = dir.file("notes.txt", b"hello");
        let mut app = new_app();
        app.add_node("일반".into(), "요약".into(), true);
        app.attach_files(1, vec![wav_path.clone()]);
        assert!(app.nodes[0].attachments.is_empty());
        assert!(
            app.status.contains("음성 → 텍스트 노드에 넣으세요"),
            "{}",
            app.status
        );
        let mut req = crate::llm::LlmRequest::new("x".into(), Vec::new(), "m".into());
        let e = crate::attach::add_to(&mut req, std::slice::from_ref(&wav_path)).unwrap_err();
        assert!(e.contains("음성 → 텍스트"), "{e}");
        app.nodes[0].mode = NodeMode::Transcribe;
        app.attach_files(1, vec![txt, wav_path.clone()]);
        assert_eq!(app.nodes[0].attachments, vec![wav_path.clone()]);
        // Dropped on the canvas, recordings make a speech-to-text node.
        app.drop_data_files(vec![wav_path.clone()], None, None);
        let made = app.nodes.last().unwrap();
        assert_eq!(
            (made.mode, made.attachments.clone()),
            (NodeMode::Transcribe, vec![wav_path])
        );
        // No recording: a clear failure, not a hang.
        app.nodes[0].attachments.clear();
        app.spawn_generate(1);
        until_done(&mut app, 1);
        assert!(
            app.nodes[0].output.contains("녹음이 없습니다"),
            "{}",
            app.nodes[0].output
        );
    }

    /// An audio node on Gnani saves one WAV through the media folder, and a speech-to-text
    /// node linked after it transcribes that file.
    #[test]
    fn gnani_audio_node_and_a_transcript_of_its_audio() {
        let fake = Fake::start(|r| match r.path.as_str() {
            "/api/v1/tts/inference" => Reply::bytes(200, "audio/wav", wav(24_000, 0.2)),
            "/stt/v3" => Reply::json(200, json!({"success":true,"transcript":"good morning"})),
            _ => Reply::json(404, json!({})),
        });
        let mut app = new_app();
        app.config.speech.gnani.base_url = fake.base.clone();
        app.config.speech.stt_engine = SttEngine::Gnani;
        app.session_keys
            .insert(Provider::Gnani, "APP-GNANI-KEY".into());
        app.add_node("읽기".into(), "Good morning everyone.".into(), true);
        app.nodes[0].mode = NodeMode::Audio;
        app.nodes[0].tts_engine = crate::speech::TtsEngine::Gnani;
        app.add_node("받아 적기".into(), String::new(), true);
        app.nodes[1].mode = NodeMode::Transcribe;
        app.nodes[1].add_input(1);
        app.spawn_generate(1);
        until_done(&mut app, 1);
        let audio = app.nodes[0]
            .audio_path
            .clone()
            .unwrap_or_else(|| panic!("{}", app.nodes[0].output));
        assert!(crate::media::is_own_media(&audio));
        let info = speech::wav_info_file(Path::new(&audio)).unwrap();
        assert_eq!(info.rate, 24_000);
        assert_eq!(app.transcribe_sources(&app.nodes[1]), vec![audio.clone()]);
        app.spawn_generate(2);
        until_done(&mut app, 2);
        assert!(
            app.nodes[1].output.starts_with("good morning"),
            "{}",
            app.nodes[1].output
        );
        assert!(
            fake.requests()
                .iter()
                .all(|r| r.header("x-api-key-id") == Some("APP-GNANI-KEY"))
        );
        let _ = std::fs::remove_file(&audio);
    }

    fn count(fake: &Fake, method: &str, path: &str) -> usize {
        fake.requests()
            .iter()
            .filter(|r| r.method == method && r.path == path)
            .count()
    }

    fn error_of(r: JobResult) -> JobError {
        match r {
            JobResult::Error(e) => e,
            other => panic!("not a failure: {}", text_of(other)),
        }
    }

    fn rtzr_job(base: &str, id: &str) -> SttJob {
        let mut j = job(SttEngine::Rtzr);
        j.speech.rtzr.base_url = base.to_string();
        j.speech.rtzr.client_id = id.to_string();
        j.speech.rtzr.client_secret = "RTZR-SECRET-SPARE".into();
        j
    }

    fn rtzr_token_reply() -> Reply {
        Reply::json(
            200,
            json!({"access_token":"TOK-1","expire_at": chrono::Utc::now().timestamp() + 21_600}),
        )
    }

    const RTZR_DONE: &str = r#"{"status":"completed","results":{"utterances":[{"start_at":0,"duration":1000,"msg":"안녕하세요","spk":0}]}}"#;

    /// V15/V10: a rejected token is renewed once, on the upload (a branch no test went
    /// through) and while the job runs (a token can run out during a long job).
    #[test]
    fn rtzr_renews_a_rejected_token_on_upload_and_while_polling() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let dir = TempDir::new("rtzr_renew");
        let file = dir.file("call.wav", &wav(8_000, 1.0));
        let issued = std::sync::Arc::new(AtomicUsize::new(0));
        let polls = std::sync::Arc::new(AtomicUsize::new(0));
        let (i2, p2) = (issued.clone(), polls.clone());
        let fake = Fake::start(move |r| {
            // The service takes only the token it gave out last.
            let current = format!("Bearer TOK-{}", i2.load(SeqCst));
            let fresh = r.header("authorization") == Some(current.as_str());
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/v1/authenticate") => {
                    let n = i2.fetch_add(1, SeqCst) + 1;
                    Reply::json(
                        200,
                        json!({"access_token": format!("TOK-{n}"),
                               "expire_at": chrono::Utc::now().timestamp() + 21_600}),
                    )
                }
                // The first token was revoked before the upload.
                ("POST", "/v1/transcribe") if fresh && i2.load(SeqCst) >= 2 => {
                    Reply::json(200, json!({"id":"tr-r"}))
                }
                ("POST", "/v1/transcribe") => {
                    Reply::json(401, json!({"code":"H0002","msg":"invalid token"}))
                }
                // The second runs out while the job runs.
                ("GET", "/v1/transcribe/tr-r") if p2.fetch_add(1, SeqCst) == 0 || !fresh => {
                    Reply::json(401, json!({"code":"H0002","msg":"token expired"}))
                }
                ("GET", "/v1/transcribe/tr-r") => {
                    Reply::bytes(200, "application/json", RTZR_DONE.into())
                }
                _ => Reply::json(404, json!({})),
            }
        });
        let j = rtzr_job(&fake.base, "RTZR-ID-RENEW");
        let (out, ..) = heard_of(j.run(&[file], &|| false, &|_| {}));
        assert_eq!(out, "안녕하세요");
        assert_eq!(
            count(&fake, "POST", "/v1/authenticate"),
            3,
            "{:?}",
            fake.paths()
        );
        assert_eq!(
            count(&fake, "POST", "/v1/transcribe"),
            2,
            "{:?}",
            fake.paths()
        );
        assert_eq!(
            count(&fake, "GET", "/v1/transcribe/tr-r"),
            2,
            "{:?}",
            fake.paths()
        );
    }

    /// V1/V2/V15: once RTZR has the recording, rate limits (more than the send retries,
    /// and a Retry-After over their cap), a 5xx, a 200 that is not JSON and a dropped
    /// connection are all waited out on the same job: the recording goes up once.
    #[test]
    fn rtzr_polling_rides_out_limits_and_server_trouble_without_uploading_again() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let dir = TempDir::new("rtzr_poll_trouble");
        let file = dir.file("call.wav", &wav(8_000, 1.0));
        let polls = std::sync::Arc::new(AtomicUsize::new(0));
        let p2 = polls.clone();
        let fake = Fake::start(move |r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => rtzr_token_reply(),
            ("POST", "/v1/transcribe") => Reply::json(200, json!({"id":"tr-p"})),
            ("GET", "/v1/transcribe/tr-p") => match p2.fetch_add(1, SeqCst) {
                0..=3 => Reply::json(429, json!({"code":"E429","msg":"slow down"})),
                // Over FAST's retry cap of 2 s: the send retries gave up on this.
                4 => Reply::json(429, json!({"msg":"slow down"})).with("retry-after", "3"),
                5 => Reply::json(503, json!({"msg":"busy"})),
                6 => Reply::bytes(200, "text/html", b"<html>gateway</html>".to_vec()),
                7 => Reply::dropped(),
                _ => Reply::bytes(200, "application/json", RTZR_DONE.into()),
            },
            _ => Reply::json(404, json!({})),
        });
        let j = rtzr_job(&fake.base, "RTZR-ID-POLL");
        let started = Instant::now();
        let (out, audio_ms, _) = heard_of(j.run(&[file], &|| false, &|_| {}));
        assert_eq!(out, "안녕하세요");
        assert_eq!(audio_ms, 1_000);
        assert_eq!(count(&fake, "POST", "/v1/transcribe"), 1, "uploaded again");
        assert_eq!(polls.load(SeqCst), 9);
        assert!(
            started.elapsed() >= Duration::from_secs(3),
            "the Retry-After was not kept"
        );
    }

    /// V2: a job that keeps failing to answer is given up with its number in the error,
    /// and the failure is not one the node tries again (that would upload it again).
    #[test]
    fn rtzr_gives_up_on_a_job_with_its_number() {
        let dir = TempDir::new("rtzr_give_up");
        let file = dir.file("call.wav", &wav(8_000, 1.0));
        let fake = Fake::start(|r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => rtzr_token_reply(),
            ("POST", "/v1/transcribe") => Reply::json(200, json!({"id":"tr-9"})),
            ("GET", "/v1/transcribe/tr-9") => Reply::json(502, json!({"msg":"bad gateway"})),
            _ => Reply::json(404, json!({})),
        });
        let j = rtzr_job(&fake.base, "RTZR-ID-GIVEUP");
        let e = error_of(j.run(&[file], &|| false, &|_| {}));
        let m = e.display(crate::i18n::Lang::Ko);
        assert!(m.contains("tr-9") && m.contains("502"), "{m}");
        assert!(!e.is_retryable(), "{m}");
        let en = e.display(crate::i18n::Lang::En);
        assert!(
            en.starts_with(
                "call.wav: could not get the result of RTZR job tr-9 — Server error 502"
            ),
            "{en}"
        );
        assert_eq!(count(&fake, "POST", "/v1/transcribe"), 1);
        assert_eq!(
            count(&fake, "GET", "/v1/transcribe/tr-9"),
            1 + Pace::FAST.poll_failures as usize
        );
    }

    /// V12: a secret across the 300-character cut of an error is still hidden.
    #[test]
    fn a_failed_job_hides_a_secret_across_the_cut() {
        let dir = TempDir::new("rtzr_cut_secret");
        let file = dir.file("call.wav", &wav(8_000, 1.0));
        let fake = Fake::start(|r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => rtzr_token_reply(),
            ("POST", "/v1/transcribe") => Reply::json(200, json!({"id":"tr-c"})),
            // "E9: " and 290 more characters: the secret starts 6 before the cut.
            ("GET", "/v1/transcribe/tr-c") => Reply::json(
                200,
                json!({"status":"failed","error":{"code":"E9",
                       "message": format!("{}RTZR-SECRET-SPARE", "x".repeat(290))}}),
            ),
            _ => Reply::json(404, json!({})),
        });
        let j = rtzr_job(&fake.base, "RTZR-ID-CUT");
        let m = error_of(j.run(&[file], &|| false, &|_| {})).display(crate::i18n::Lang::Ko);
        assert!(m.contains("E9: xxx") && !m.contains("RTZR-S"), "{m}");
    }

    /// I6: the progress lines of a run read in the UI's language.
    #[test]
    fn progress_reads_in_the_ui_language() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let dir = TempDir::new("rtzr_progress_en");
        let file = dir.file("call.wav", &wav(8_000, 1.0));
        let polls = std::sync::Arc::new(AtomicUsize::new(0));
        let p2 = polls.clone();
        let fake = Fake::start(move |r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => rtzr_token_reply(),
            ("POST", "/v1/transcribe") => Reply::json(200, json!({"id":"tr-en"})),
            ("GET", "/v1/transcribe/tr-en") if p2.fetch_add(1, SeqCst) == 0 => {
                Reply::json(200, json!({"id":"tr-en"}))
            }
            ("GET", "/v1/transcribe/tr-en") => {
                Reply::bytes(200, "application/json", RTZR_DONE.into())
            }
            _ => Reply::json(404, json!({})),
        });
        let mut j = rtzr_job(&fake.base, "RTZR-ID-EN");
        j.lang = crate::i18n::Lang::En;
        let seen = Mutex::new(Vec::new());
        text_of(j.run(&[file], &|| false, &|m| seen.lock().unwrap().push(m)));
        let seen = seen.into_inner().unwrap();
        assert!(
            seen.iter().any(|m| m.ends_with("RTZR · uploading")),
            "{seen:?}"
        );
        assert!(
            seen.iter().any(|m| m.contains("RTZR · transcribing · 0s")),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .all(|m| !m.chars().any(|c| ('가'..='힣').contains(&c))),
            "{seen:?}"
        );
    }

    /// The progress lines of an English run of `j` on `file` (none with Korean in it).
    fn english_progress(mut j: SttJob, file: &str) -> Vec<String> {
        j.lang = crate::i18n::Lang::En;
        let seen = Mutex::new(Vec::new());
        text_of(j.run(&[file.to_string()], &|| false, &|m| {
            seen.lock().unwrap().push(m)
        }));
        let seen = seen.into_inner().unwrap();
        assert!(
            seen.iter()
                .all(|m| !m.chars().any(|c| ('가'..='힣').contains(&c))),
            "{seen:?}"
        );
        seen
    }

    /// I6: Gnani, CLOVA (async and sync) and Gemini (inline and through the Files API)
    /// report their progress in the UI's language too.
    #[test]
    fn every_engine_reports_progress_in_the_ui_language() {
        let has = |seen: &[String], s: &str| {
            assert!(seen.iter().any(|m| m.contains(s)), "{s}: {seen:?}");
        };
        let dir = TempDir::new("progress_en_all");
        // Gnani batch.
        let long = dir.file("long.wav", &wav(8_000, 40.0));
        let gnani = Fake::start(|r| {
            let me = r.header("host").unwrap_or("").to_string();
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/stt/v3/batch/jobs") => Reply::json(201, json!({"job_id":"jp"})),
                ("POST", "/stt/v3/batch/jobs/jp/start") => Reply::json(202, json!({})),
                ("GET", "/stt/v3/batch/jobs/jp") => Reply::json(200, json!({"status":"COMPLETED"})),
                ("GET", "/stt/v3/batch/jobs/jp/files?status=COMPLETED") => Reply::json(
                    200,
                    json!({"data":[{"original_path":"long.wav","status":"COMPLETED",
                                    "transcript_url":format!("http://{me}/t/1")}]}),
                ),
                ("GET", "/t/1") => Reply::json(200, json!({"full_transcript":"hello"})),
                _ => Reply::json(404, json!({})),
            }
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = gnani.base.clone();
        has(&english_progress(j, &long), "Gnani · uploading");
        // CLOVA: async and polled, then a server that wants a callback for async: sync.
        let short = dir.file("short.wav", &wav(8_000, 2.0));
        let done = json!({"result":"COMPLETED","text":"hello","segments":[]});
        let clova = |refuse: bool| {
            let done = done.clone();
            let polls = std::sync::atomic::AtomicUsize::new(0);
            Fake::start(move |r| match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/c/recognizer/upload") => {
                    let params: serde_json::Value =
                        serde_json::from_str(&r.part("params").unwrap_or_default())
                            .unwrap_or_default();
                    match (params["completion"].as_str(), refuse) {
                        (Some("sync"), _) => Reply::json(200, done.clone()),
                        (_, true) => Reply::json(
                            400,
                            json!({"result":"ERROR_REQUEST_PARAMETER","message":"callback is required for async"}),
                        ),
                        _ => Reply::json(200, json!({"token":"tk","result":"SUCCEEDED"})),
                    }
                }
                ("GET", "/c/recognizer/tk") => {
                    if polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                        Reply::json(200, json!({"result":"PROCESSING"}))
                    } else {
                        Reply::json(200, done.clone())
                    }
                }
                _ => Reply::json(404, json!({})),
            })
        };
        for refuse in [false, true] {
            let fake = clova(refuse);
            let mut j = job(SttEngine::Clova);
            j.speech.clova.invoke_url = format!("{}/c", fake.base);
            j.speech.clova.secret_key = "CLOVA-SECRET".into();
            let seen = english_progress(j, &short);
            has(&seen, "CLOVA · uploading");
            if refuse {
                has(&seen, "CLOVA · processing in one request");
            } else {
                has(&seen, "CLOVA · PROCESSING · 0s");
            }
        }
        // Gemini: inline, and over 20 MB through the Files API.
        let big = dir.file("big.wav", &wav(48_000, 220.0));
        let gemini = Fake::start(|r| {
            let me = r.header("host").unwrap_or("").to_string();
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/upload/v1beta/files") => Reply::json(200, json!({}))
                    .with("x-goog-upload-url", &format!("http://{me}/up/s")),
                ("POST", "/up/s") => Reply::json(
                    200,
                    json!({"file":{"name":"files/f","uri":"https://g/files/f","state":"ACTIVE"}}),
                ),
                ("DELETE", "/v1beta/files/f") => Reply::json(200, json!({})),
                (_, p) if p.contains(":generateContent") => Reply::json(
                    200,
                    json!({"candidates":[{"content":{"parts":[{"text":"hello"}]},"finishReason":"STOP"}]}),
                ),
                _ => Reply::json(404, json!({})),
            }
        });
        for file in [&short, &big] {
            let mut j = job(SttEngine::Gemini);
            j.gemini_endpoint = format!("{}/v1beta/models/{{model}}:generateContent", gemini.base);
            let seen = english_progress(j, file);
            has(&seen, "Gemini · transcribing");
            if file == &big {
                has(&seen, "Gemini · uploading");
            }
        }
    }

    /// V12: Gnani's short route can answer 200 with success:false; a key it echoes stays
    /// out of the error.
    #[test]
    fn gnani_rest_failure_keeps_the_key_out() {
        let dir = TempDir::new("gnani_rest_fail");
        let file = dir.file("short.wav", &wav(8_000, 2.0));
        let fake = Fake::start(|r| match r.path.as_str() {
            "/stt/v3" => Reply::json(
                200,
                json!({"success":false,"error":{"type":"INVALID_KEY",
                       "message":"key GNANI-K is not valid"}}),
            ),
            _ => Reply::json(404, json!({})),
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        let m = error_of(j.run(&[file], &|| false, &|_| {})).display(crate::i18n::Lang::Ko);
        assert!(m.contains("INVALID_KEY") && !m.contains("GNANI-K"), "{m}");
    }

    /// V2: a Gnani job given up on (its status keeps failing) is cancelled on Gnani's side,
    /// so it stops billing, and its number goes into the error.
    #[test]
    fn gnani_gives_up_on_a_job_with_a_cancel_and_its_number() {
        let dir = TempDir::new("gnani_give_up");
        let file = dir.file("long.wav", &wav(8_000, 40.0));
        let fake = Fake::start(|r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/stt/v3/batch/jobs") => {
                Reply::json(201, json!({"job_id":"job-g","status":"CREATED"}))
            }
            ("POST", "/stt/v3/batch/jobs/job-g/start") => {
                Reply::json(202, json!({"status":"STARTING"}))
            }
            ("GET", "/stt/v3/batch/jobs/job-g") => Reply::json(500, json!({"detail":"down"})),
            ("POST", "/stt/v3/batch/jobs/job-g/cancel") => {
                Reply::json(200, json!({"status":"CANCELLING"}))
            }
            _ => Reply::json(404, json!({})),
        });
        let mut j = job(SttEngine::Gnani);
        j.speech.gnani.base_url = fake.base.clone();
        let e = error_of(j.run(&[file], &|| false, &|_| {}));
        let m = e.display(crate::i18n::Lang::Ko);
        assert!(m.contains("job-g"), "{m}");
        assert!(!e.is_retryable(), "{m}");
        let cancel = fake
            .requests()
            .into_iter()
            .find(|r| r.path.ends_with("/cancel"))
            .expect("no cancel sent");
        assert_eq!(cancel.json()["reason"], "gave up in Symphony Canvas");
        assert_eq!(count(&fake, "POST", "/stt/v3/batch/jobs"), 1);
        assert_eq!(
            count(&fake, "GET", "/stt/v3/batch/jobs/job-g"),
            1 + Pace::FAST.poll_failures as usize
        );
    }

    /// V1: a rate limit does not earn a speech-to-text node the extra tries a model node
    /// gets: each try uploaded every recording again, and was billed again.
    #[test]
    fn a_rate_limit_never_tries_a_speech_node_again() {
        let mut app = new_app();
        app.add_node("받아 적기".into(), String::new(), true);
        let id = app.nodes[0].id;
        app.nodes[0].mode = NodeMode::Transcribe;
        let limited = JobError::Throttled(429, "slow down".into(), 3);
        assert!(!app.schedule_retry(id, &limited), "tried again");
        // A model node still is.
        app.nodes[0].mode = NodeMode::Normal;
        assert!(app.schedule_retry(id, &limited));
    }

    /// 12-26, B12: once a recording was paid for, a passing error is no try to repeat: the
    /// next one would send that recording again. Before any was, it is.
    #[test]
    fn a_paid_recording_is_not_sent_again() {
        let j = job(SttEngine::OpenAi);
        let gone = || JobError::Network("끊김".to_string());
        assert!(j.spent(gone(), Bill::default()).is_retryable());
        let mut bill = Bill::default();
        bill.add(None, Some(0.1), Some(60.0));
        assert!(!j.spent(gone(), bill).is_retryable());
    }

    /// 12-26, B13: a transcript Gemini broke off (`OTHER`) is kept and says so; one with
    /// nothing in it is an error that says what it cost.
    #[test]
    fn a_broken_off_transcript_says_so() {
        let dir = TempDir::new("gemini-other");
        let small = dir.file("s.wav", &wav(8_000, 1.0));
        for said in ["안녕하세요", ""] {
            let fake = Fake::start(move |_| {
                Reply::json(
                    200,
                    json!({
                    "candidates":[{"content":{"parts":[{"text": said}]},"finishReason":"OTHER"}],
                    "usageMetadata":{"promptTokenCount":3200,"candidatesTokenCount":40}}),
                )
            });
            let mut j = job(SttEngine::Gemini);
            j.gemini_endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
            match j.run(std::slice::from_ref(&small), &|| false, &|_| {}) {
                JobResult::Priced { text, .. } => {
                    assert!(!said.is_empty() && text.starts_with(said), "{text}");
                    assert!(text.contains("[잘림]") && text.contains("OTHER"), "{text}");
                }
                JobResult::Error(JobError::SpentPriced(..)) => assert!(said.is_empty()),
                other => panic!("{}", text_of(other)),
            }
        }
    }

    /// V6: the OpenAI pieces that went through before one failed stay billed.
    #[test]
    fn openai_keeps_the_cost_of_the_pieces_before_a_failure() {
        let dir = TempDir::new("openai_spent");
        let long = dir.file("long.wav", &wav(16_000, 840.0));
        let fake = Fake::start(|r| {
            let n = r.part_bytes("file").map_or(0, |b| b.len());
            if (n as u64) < OPENAI_PIECE_BYTES / 2 {
                return Reply::json(400, json!({"error":{"message":"bad piece"}}));
            }
            Reply::json(
                200,
                json!({"text":"앞부분","usage":{"type":"duration","seconds":600.0}}),
            )
        });
        let mut j = job(SttEngine::OpenAi);
        j.openai_endpoint = format!("{}/v1/responses", fake.base);
        match error_of(j.run(&[long], &|| false, &|_| {})) {
            JobError::SpentPriced(inner, used, cost) => {
                assert!(inner.display(crate::i18n::Lang::Ko).contains("bad piece"));
                assert_eq!(used.calls, 1);
                // Ten minutes at $0.0045.
                assert!((cost.unwrap() - 0.045).abs() < 1e-9, "{cost:?}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fake.requests().len(), 2);
    }

    /// 12-31: run again after its last piece failed, a long recording asks for that piece
    /// only, is billed for that one, and the words of the first are there.
    #[test]
    fn openai_goes_on_where_a_long_recording_failed() {
        let dir = TempDir::new("openai_go_on");
        let long = dir.file("long.wav", &wav(16_000, 840.0));
        let broken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let its = broken.clone();
        let fake = Fake::start(move |r| {
            let n = r.part_bytes("file").map_or(0, |b| b.len());
            let last = (n as u64) < OPENAI_PIECE_BYTES / 2;
            if last && its.load(std::sync::atomic::Ordering::SeqCst) {
                return Reply::json(400, json!({"error":{"message":"bad piece"}}));
            }
            let text = if last { "뒷부분" } else { "앞부분" };
            Reply::json(
                200,
                json!({"text": text, "usage":{"type":"duration","seconds":60.0}}),
            )
        });
        let mut j = job(SttEngine::OpenAi);
        j.openai_endpoint = format!("{}/v1/responses", fake.base);
        j.keywords = vec!["심포니".into(), "RTZR".into()];
        error_of(j.run(std::slice::from_ref(&long), &|| false, &|_| {}));
        assert_eq!(fake.requests().len(), 2);
        broken.store(false, std::sync::atomic::Ordering::SeqCst);
        match j.run(std::slice::from_ref(&long), &|| false, &|_| {}) {
            JobResult::Priced { text, cost, .. } => {
                assert_eq!(text, "앞부분\n뒷부분");
                assert!(
                    (cost.unwrap() - OPENAI_USD_PER_MIN).abs() < 1e-9,
                    "{cost:?}"
                );
            }
            other => panic!("{}", text_of(other)),
        }
        assert_eq!(
            fake.requests().len(),
            3,
            "the first piece was asked for again"
        );
        // Once it is whole, a new run listens to all of it.
        text_of(j.run(&[long], &|| false, &|_| {}));
        assert_eq!(fake.requests().len(), 5);
        // The words to expect go with every piece.
        for r in fake.requests() {
            let body = String::from_utf8_lossy(&r.body).to_string();
            assert_eq!(body.matches("name=\"keywords[]\"").count(), 2);
            assert!(body.contains("심포니") && body.contains("RTZR"));
        }
    }

    /// 12-31: each of OpenAI's models is told the words to expect the way it takes them.
    #[test]
    fn openai_is_told_the_words_to_expect() {
        let words = ["심포니".to_string(), "RTZR".to_string()];
        assert_eq!(
            openai_words("gpt-transcribe", &words),
            [
                ("keywords[]", "심포니".to_string()),
                ("keywords[]", "RTZR".to_string())
            ]
        );
        for model in ["whisper-1", "gpt-4o-transcribe", "gpt-4o-mini-transcribe"] {
            assert_eq!(
                openai_words(model, &words),
                [("prompt", "심포니, RTZR".to_string())]
            );
        }
        assert!(openai_words("gpt-4o-transcribe-diarize", &words).is_empty());
        assert!(openai_words("gpt-transcribe", &[]).is_empty());
    }

    /// V6: a second recording that fails keeps the length of the first on the card.
    #[test]
    fn rtzr_keeps_the_length_of_the_recordings_before_a_failure() {
        let dir = TempDir::new("rtzr_spent");
        let a = dir.file("a.wav", &wav(8_000, 1.0));
        let b = dir.file("b.wav", &wav(8_000, 1.0));
        let uploads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let u2 = uploads.clone();
        let fake = Fake::start(move |r| match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/v1/authenticate") => rtzr_token_reply(),
            ("POST", "/v1/transcribe") => {
                if u2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    Reply::json(200, json!({"id":"tr-a"}))
                } else {
                    Reply::json(400, json!({"code":"H0001","msg":"bad format"}))
                }
            }
            ("GET", "/v1/transcribe/tr-a") => {
                Reply::bytes(200, "application/json", RTZR_DONE.into())
            }
            _ => Reply::json(404, json!({})),
        });
        let j = rtzr_job(&fake.base, "RTZR-ID-SPENT");
        match error_of(j.run(&[a, b], &|| false, &|_| {})) {
            JobError::SpentPriced(inner, used, cost) => {
                let m = inner.display(crate::i18n::Lang::Ko);
                assert!(m.contains("형식"), "{m}");
                assert_eq!(used.audio_ms, 1_000);
                assert_eq!(cost, None, "billed in KRW");
            }
            other => panic!("{other:?}"),
        }
    }

    /// V4: each OpenAI piece is read from the file as it is sent, not all of them first
    /// (a 4 GB WAV was read into memory whole).
    #[test]
    fn openai_reads_each_piece_as_it_sends_it() {
        let dir = TempDir::new("openai_lazy");
        let long = dir.file("long.wav", &wav(16_000, 840.0));
        let path = long.clone();
        // The second piece's samples start right after the first piece's 24 MB.
        let second = 44 + (OPENAI_PIECE_BYTES - 44);
        let fake = Fake::start(move |r| {
            let piece = r.part_bytes("file").unwrap_or_default();
            if piece.len() as u64 > OPENAI_PIECE_BYTES / 2 {
                // While the first is in, the file changes where the second piece is.
                use std::io::{Seek, SeekFrom, Write};
                let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
                f.seek(SeekFrom::Start(second + 100)).unwrap();
                f.write_all(b"ZZZZ").unwrap();
            }
            Reply::json(200, json!({"text":"조각"}))
        });
        let mut j = job(SttEngine::OpenAi);
        j.openai_endpoint = format!("{}/v1/responses", fake.base);
        text_of(j.run(&[long], &|| false, &|_| {}));
        let reqs = fake.requests();
        assert_eq!(reqs.len(), 2);
        let tail = reqs[1].part_bytes("file").unwrap();
        assert_eq!(
            &tail[44 + 100..44 + 104],
            b"ZZZZ",
            "read before it was sent"
        );
    }

    /// A WAVE_FORMAT_EXTENSIBLE file: 24-bit stereo, `data` bytes of samples, its real
    /// format code in the SubFormat GUID.
    fn extensible_wav(data: usize, sub_format: u16) -> Vec<u8> {
        let (channels, bits, rate) = (2u16, 24u16, 48_000u32);
        let align = channels * bits / 8;
        let mut v = Vec::with_capacity(68 + data);
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&((60 + data) as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&40u32.to_le_bytes());
        v.extend_from_slice(&speech::WAVE_EXTENSIBLE.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
        v.extend_from_slice(&align.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(&22u16.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(&3u32.to_le_bytes());
        v.extend_from_slice(&sub_format.to_le_bytes());
        v.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
        ]);
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data as u32).to_le_bytes());
        v.resize(v.len() + data, 0x11);
        v
    }

    /// V9: a 24-bit stereo WAVE_FORMAT_EXTENSIBLE file over 25 MB goes in pieces whose
    /// headers say what the samples are; a compressed one is refused before sending.
    #[test]
    fn openai_splits_extensible_wavs_and_refuses_compressed_ones() {
        let dir = TempDir::new("openai_extensible");
        // A whole number of 6-byte frames, over 25 MB.
        let data = 27_262_974;
        let pcm = dir.file("studio.wav", &extensible_wav(data, 1));
        let fake = Fake::start(|_| Reply::json(200, json!({"text":"조각"})));
        let mut j = job(SttEngine::OpenAi);
        j.openai_endpoint = format!("{}/v1/responses", fake.base);
        text_of(j.run(&[pcm], &|| false, &|_| {}));
        let reqs = fake.requests();
        assert_eq!(reqs.len(), 2);
        let mut total = 0;
        for r in &reqs {
            let b = r.part_bytes("file").unwrap();
            let info = speech::wav_info_bytes(&b).unwrap();
            assert_eq!(
                (
                    info.format,
                    info.channels,
                    info.bits,
                    info.block_align,
                    info.rate
                ),
                (1, 2, 24, 6, 48_000)
            );
            assert_eq!(info.data_len % 6, 0);
            assert_eq!(info.data_len, b.len() as u64 - 44);
            total += info.data_len;
        }
        assert_eq!(total, data as u64);
        // ADPCM: its pieces would need fields a plain header leaves out.
        let adpcm = dir.file("adpcm.wav", &extensible_wav(data, 2));
        let e = error_of(j.run(&[adpcm], &|| false, &|_| {}));
        let m = e.display(crate::i18n::Lang::Ko);
        assert!(m.contains("코드 2"), "{m}");
        let en = e.display(crate::i18n::Lang::En);
        assert!(
            en.contains("this WAV format (code 2) cannot be split"),
            "{en}"
        );
        assert_eq!(fake.requests().len(), 2, "sent anyway");
    }

    /// V13: Gemini 3.1 Flash-Lite's audio tokens are priced at its audio rate.
    #[test]
    fn gemini_prices_audio_tokens_at_the_audio_rate() {
        let dir = TempDir::new("gemini_audio_rate");
        let small = dir.file("s.wav", &wav(8_000, 1.0));
        let fake = Fake::start(|r| {
            if !r.path.contains(":generateContent") {
                return Reply::json(404, json!({}));
            }
            Reply::json(
                200,
                json!({"candidates":[{"content":{"parts":[{"text":"안녕하세요"}]},"finishReason":"STOP"}],
                       "usageMetadata":{"promptTokenCount":1000,"candidatesTokenCount":100,
                         "promptTokensDetails":[{"modality":"AUDIO","tokenCount":960},
                                                {"modality":"TEXT","tokenCount":40}]}}),
            )
        });
        let mut j = job(SttEngine::Gemini);
        j.gemini_model = "gemini-3.1-flash-lite".into();
        j.gemini_endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
        match j.run(&[small], &|| false, &|_| {}) {
            JobResult::Priced { cost, model, .. } => {
                assert_eq!(model, "gemini-3.1-flash-lite");
                // 40 text tokens at $0.25, 960 audio tokens at $0.50 and 100 out at $1.50
                // a million: $0.00001 + $0.00048 + $0.00015.
                assert!((cost.unwrap() - 0.00064).abs() < 1e-12, "{cost:?}");
            }
            other => panic!("{}", text_of(other)),
        }
    }

    /// V14: an address box left empty means the address it shows as its hint.
    #[test]
    fn an_empty_address_box_means_the_address_it_shows() {
        let mut app = new_app();
        app.config.speech.rtzr.base_url = "  ".into();
        app.config.speech.gnani.base_url = String::new();
        app.add_node("받아 적기".into(), String::new(), true);
        app.nodes[0].mode = NodeMode::Transcribe;
        let j = app.stt_job(&app.nodes[0]);
        assert_eq!(j.speech.rtzr.base_url, speech::RTZR_BASE);
        assert_eq!(j.speech.gnani.base_url, speech::GNANI_BASE);
        assert_eq!(app.gnani_tts_config().base_url, speech::GNANI_BASE);
        // A typed one is kept.
        app.config.speech.rtzr.base_url = "http://127.0.0.1:9".into();
        assert_eq!(
            app.stt_job(&app.nodes[0]).speech.rtzr.base_url,
            "http://127.0.0.1:9"
        );
    }

    /// V11: a linked audio node with no sound file fails the transcript before anything
    /// is uploaded (it was left out without a word, the rest read as the whole).
    #[test]
    fn a_linked_audio_node_without_its_sound_stops_the_transcript() {
        let fake = services(SttEngine::Rtzr);
        let dir = TempDir::new("missing_audio");
        let wav_path = dir.file("회의.wav", &wav(8_000, 1.0));
        let mut app = new_app();
        set_engine(&mut app, SttEngine::Rtzr, &fake.base);
        app.add_node("읽기".into(), "안녕하세요".into(), true);
        app.nodes[0].mode = NodeMode::Audio;
        app.add_node("받아 적기".into(), String::new(), true);
        app.nodes[1].mode = NodeMode::Transcribe;
        app.nodes[1].add_input(1);
        app.attach_files(2, vec![wav_path]);
        app.spawn_generate(2);
        until_done(&mut app, 2);
        assert!(
            app.nodes[1]
                .output
                .contains("'읽기'에 소리 파일이 없습니다"),
            "{}",
            app.nodes[1].output
        );
        assert!(
            fake.requests().iter().all(|r| r.path != "/v1/transcribe"),
            "{:?}",
            fake.paths()
        );
    }

    /// V3: a paid transcript is in the batch estimate: OpenAI by the minute, Gemini by
    /// its tokens, RTZR (billed in KRW) without a price, as an unpriced model is.
    #[test]
    fn the_estimate_counts_paid_transcripts() {
        let dir = TempDir::new("estimate_stt");
        let wav_path = dir.file("회의.wav", &wav(8_000, 120.0));
        let mut app = new_app();
        app.add_node("받아 적기".into(), String::new(), true);
        let id = app.nodes[0].id;
        app.nodes[0].mode = NodeMode::Transcribe;
        app.attach_files(id, vec![wav_path]);
        let guess = |app: &App| {
            app.estimate_run(&[id])
                .nodes
                .into_iter()
                .find(|g| g.id == id)
                .expect("not in the estimate")
        };
        app.config.speech.stt_engine = SttEngine::OpenAi;
        // Two minutes at $0.0045.
        assert!((guess(&app).usd.unwrap() - 0.009).abs() < 1e-9);
        app.config.speech.stt_engine = SttEngine::Rtzr;
        assert_eq!(guess(&app).usd, None);
        app.config.speech.stt_engine = SttEngine::Gemini;
        app.config.speech.gemini_model = "gemini-3.1-flash-lite".into();
        let g = guess(&app);
        assert_eq!(g.input, 3_840, "32 tokens a second");
        // Audio in at $0.50 a million (not text's $0.25), the guessed output at $1.50.
        let want = (3_840.0 * 0.50 + g.output as f64 * 1.50) / 1e6;
        assert!(
            (g.usd.unwrap() - want).abs() < 1e-12,
            "{:?} vs {want}",
            g.usd
        );
    }

    fn transcriber_job(base: &str) -> SttJob {
        let mut j = job(SttEngine::Gemini);
        j.gemini_endpoint = format!("{base}/v1beta/models/{{model}}:generateContent");
        j.gemini_model = GEMINI_TRANSCRIBE.into();
        j.gemini_chat_model = "gemini-3.8-flash".into();
        j.speech.stt_language = "ko-KR".into();
        j.diarize = true;
        j.keywords = vec!["심포니".into()];
        j
    }

    fn labelled_answer() -> Reply {
        let said =
            |who: &str, text: &str| json!({"audioTranscription":{"speakerLabel":who,"text":text}});
        Reply::json(
            200,
            json!({"candidates":[{"content":{"parts":[said("spk:0","안녕하세요"),
                    said("spk:1","네,"), said("spk:1","반갑습니다")]},"finishReason":"STOP"}],
                "usageMetadata":{"promptTokenCount":1000,"candidatesTokenCount":100}}),
        )
    }

    /// The transcript model takes settings, not an instruction, and answers with speakers.
    #[test]
    fn the_transcript_model_is_asked_its_own_way() {
        let dir = TempDir::new("transcriber");
        let short = dir.file("s.wav", &wav(8_000, 1.0));
        let fake = Fake::start(|_| labelled_answer());
        let j = transcriber_job(&fake.base);
        let JobResult::Priced {
            text, model, cost, ..
        } = j.run(&[short], &|| false, &|_| {})
        else {
            panic!("not priced")
        };
        assert_eq!(text, "화자 1: 안녕하세요\n화자 2: 네, 반갑습니다");
        assert_eq!(model, GEMINI_TRANSCRIBE);
        // $1.25 a million in, $7.50 out.
        assert!((cost.unwrap() - 0.002).abs() < 1e-12, "{cost:?}");
        let r = &fake.requests()[0];
        assert_eq!(r.path, "/v1beta/models/gemini-transcribe-1:generateContent");
        let b = r.json();
        assert_eq!(b["contents"][0]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(
            b["generationConfig"],
            json!({"audioTranscriptionConfig":{"diarization":true,"languageCodes":["ko-KR"],
                "customVocabulary":["심포니"]}})
        );
    }

    /// Speakers of a recording over 15 minutes, or of unknown length, are told apart by the
    /// language model; without speakers the transcript model hears it all.
    #[test]
    fn long_recordings_with_speakers_go_to_the_language_model() {
        let dir = TempDir::new("transcriber_long");
        let long = dir.file("l.wav", &wav(8_000, 901.0));
        let edge = dir.file("e.wav", &wav(8_000, 900.0));
        let unknown = dir.file("u.mp3", b"not really");
        let mut j = transcriber_job("http://127.0.0.1:9");
        let model = |j: &SttJob, p: &str| j.gemini_for(Path::new(p)).to_string();
        assert_eq!(model(&j, &edge), GEMINI_TRANSCRIBE);
        assert_eq!(model(&j, &long), "gemini-3.8-flash");
        assert_eq!(model(&j, &unknown), "gemini-3.8-flash");
        j.diarize = false;
        assert_eq!(model(&j, &long), GEMINI_TRANSCRIBE);
        // A model named in the settings is kept as it is.
        j.diarize = true;
        j.gemini_model = "gemini-3.1-flash-lite".into();
        assert_eq!(model(&j, &long), "gemini-3.1-flash-lite");
    }

    /// An audio node read by Gemini, transcribed by the node after it with the default model.
    #[test]
    fn gemini_reads_and_hears_on_the_canvas() {
        let fake = Fake::start(|r| {
            if r.path.contains("-tts:") {
                Reply::json(
                    200,
                    json!({"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"audio/wav",
                        "data":crate::llm::base64(&wav(24_000, 0.2))}}]},"finishReason":"STOP"}],
                        "usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":1000}}),
                )
            } else {
                labelled_answer()
            }
        });
        let mut app = new_app();
        app.config.provider = Provider::Gemini;
        app.config.endpoint = format!("{}/v1beta/models/{{model}}:generateContent", fake.base);
        app.config.speech.stt_engine = SttEngine::Gemini;
        app.session_key = "G-KEY".into();
        app.add_node("읽기".into(), "안녕하세요.".into(), true);
        app.nodes[0].mode = NodeMode::Audio;
        app.nodes[0].tts_engine = crate::speech::TtsEngine::Gemini;
        app.add_node("받아 적기".into(), String::new(), true);
        app.nodes[1].mode = NodeMode::Transcribe;
        app.nodes[1].add_input(1);
        let est = app.estimate_run(&[1]);
        assert!(est.nodes[0].usd.is_some_and(|c| c > 0.0), "{:?}", est.nodes);
        app.spawn_generate(1);
        until_done(&mut app, 1);
        let audio = app.nodes[0]
            .audio_path
            .clone()
            .unwrap_or_else(|| panic!("{}", app.nodes[0].output));
        let want = crate::pricing::cost(
            crate::voice::MODELS[0],
            &app.nodes[0].last_usage.expect("no usage on the card"),
            chrono::Utc::now(),
        );
        assert!(want.is_some() && app.nodes[0].last_cost == want);
        app.spawn_generate(2);
        until_done(&mut app, 2);
        assert!(
            app.nodes[1].output.starts_with("안녕하세요 네, 반갑습니다"),
            "{}",
            app.nodes[1].output
        );
        assert!(fake.paths()[1].contains(GEMINI_TRANSCRIBE));
        let _ = std::fs::remove_file(&audio);
    }
}
