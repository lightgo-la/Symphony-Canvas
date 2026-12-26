//! Gnani.ai (Vachana): the "Evon" language model (OpenAI-compatible chat/completions),
//! text to speech (`/api/v1/tts/inference`) and speech to text (`/stt/v3`, batch jobs).
//!
//! One key (`X-API-Key-ID`) serves all three, and the Free/PAYG plans allow one request a
//! second and one at once per key, so every call goes through `speech::gnani_gate()`.
//! Korean is not among Gnani's speech languages (Indian languages and en-IN only).

use crate::llm::{
    ChatMessage, LlmClient, LlmError, LlmOutput, LlmRequest, ToolCall, ToolSpec, ToolStep,
    ToolTurn, Usage,
};
use crate::run::JobError;
use crate::speech::{self, Gate, GnaniSpeech, Held, Pace, Try};
use crate::transcribe::{Ctx, Heard};
use std::path::Path;
use std::time::{Duration, Instant};

/// The one model the language model API serves.
pub const LLM_MODEL: &str = "evon-v3.5";
/// Output limit of the Free/PAYG plans (thinking included).
pub const MAX_OUTPUT: u32 = 16_000;
/// Environment variable read when no key is entered.
pub const KEY_ENV: &str = "GNANI_API_KEY";
/// Characters one speech request takes, and the most one audio node sends in all.
pub const TTS_PIECE_CHARS: usize = 2048;
pub const TTS_MAX_CHARS: usize = 20_000;
/// The sample format every speech piece is asked for, so the pieces join into one file.
pub const TTS_RATE: u32 = 24_000;
/// What the short (REST) transcript route takes; longer or larger files go to a batch job.
pub const STT_REST_SECONDS: f64 = 30.0;
pub const STT_MULTIPART_BYTES: u64 = 10 * 1024 * 1024;
pub const STT_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// Error codes of a 429 that waiting a few seconds does not fix.
const FINAL_429: &[&str] = &["daily_token_quota_exceeded"];
const BATCH_FORMATS: &[&str] = &[
    "wav", "mp3", "mp4", "flac", "ogg", "opus", "m4a", "aac", "webm", "amr",
];

fn to_llm(e: JobError) -> LlmError {
    match e {
        JobError::Cancelled => LlmError::Cancelled,
        JobError::Timeout => LlmError::Timeout,
        JobError::MissingKey => LlmError::MissingKey,
        JobError::Network(m) => LlmError::Transport(m),
        JobError::ApiStatus(s, m) => LlmError::Api(s, m),
        JobError::Throttled(s, m, w) => LlmError::Throttled(s, m, w),
        JobError::Parse(m) | JobError::Other(m) => LlmError::BadResponse(m),
        other => LlmError::BadResponse(other.display(crate::i18n::Lang::Ko)),
    }
}

/// The key entered, else the environment variable.
pub fn resolve_key(entered: Option<&str>) -> Option<String> {
    entered
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var(KEY_ENV)
                .ok()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
        })
}

// ── Language model ─────────────────────────────────────────────────

/// The Evon chat client. It thinks by default and thinking counts toward `max_tokens`
/// (an empty answer cut at the limit), so it is told not to think unless the node asks.
pub struct GnaniClient {
    pub endpoint: String,
    pub api_key: Option<String>,
    pub timeout: Duration,
    pub gate: &'static Gate,
    pub pace: Pace,
}

impl GnaniClient {
    pub fn new(endpoint: impl Into<String>, api_key: Option<String>, timeout: Duration) -> Self {
        Self {
            endpoint: endpoint.into(),
            api_key,
            timeout,
            gate: speech::gnani_gate(),
            pace: Pace::for_app(),
        }
    }

    fn key(&self) -> Result<String, LlmError> {
        resolve_key(self.api_key.as_deref()).ok_or(LlmError::MissingKey)
    }

    /// Posts `body` through the gate; `stop` ends a wait for the turn (a cancel).
    fn post(
        &self,
        body: &serde_json::Value,
        stop: &dyn Fn() -> bool,
    ) -> Result<Held<'static>, LlmError> {
        let key = self.key()?;
        let client = crate::http::api_client(self.timeout).map_err(LlmError::Transport)?;
        let secrets = vec![key.clone()];
        let t = Try {
            gate: Some(self.gate),
            pace: self.pace,
            deadline: Instant::now() + self.timeout,
            stop,
            secrets: &secrets,
            final_codes: FINAL_429,
        };
        speech::send(&t, &mut || {
            Ok(client
                .post(&self.endpoint)
                .header("X-API-Key-ID", &key)
                .json(body))
        })
        .map_err(to_llm)
    }
}

/// `reasoning_effort` for the node's depth: none unless it asks for thinking (max = high).
pub fn reasoning_effort(effort: Option<&str>) -> &'static str {
    match effort {
        Some("low") => "low",
        Some("medium") => "medium",
        Some("high" | "max") => "high",
        _ => "none",
    }
}

/// The request body. Only documented fields: anything else is refused (400
/// `unknown_parameter`), DeepSeek's `thinking` included.
pub fn chat_body(req: &LlmRequest, stream: bool) -> Result<serde_json::Value, LlmError> {
    if req.prompt.trim().is_empty() {
        return Err(LlmError::EmptyPrompt);
    }
    if req.web_search {
        return Err(LlmError::BadResponse(
            "이 공급자에는 내장 웹 검색이 없습니다 — 'AI 내장 검색' 대신 '웹 검색 + 답변' 모드를 쓰세요"
                .to_string(),
        ));
    }
    if !req.images.is_empty() || !req.documents.is_empty() {
        return Err(LlmError::BadResponse(
            "Gnani Evon은 이미지와 PDF를 받지 않습니다 — 이 노드의 AI를 Claude나 Gemini로 바꾸세요"
                .to_string(),
        ));
    }
    let mut messages = req.messages();
    if let Some(schema) = &req.json_schema {
        let at = messages.iter().take_while(|m| m.role == "system").count();
        messages.insert(
            at,
            ChatMessage {
                role: "system".to_string(),
                content: crate::llm::schema_instruction(schema),
            },
        );
    }
    let model = if req.model.trim().is_empty() {
        LLM_MODEL
    } else {
        req.model.trim()
    };
    let mut body = serde_json::json!({
        "model": model,
        "messages": messages
            .iter()
            .map(|m| serde_json::json!({"role": m.role, "content": m.content}))
            .collect::<Vec<_>>(),
        "reasoning_effort": reasoning_effort(req.effort.as_deref()),
    });
    if let Some(max) = req.max_tokens {
        body["max_tokens"] = max.clamp(1, MAX_OUTPUT).into();
    }
    if let Some(t) = req.temperature.filter(|t| t.is_finite()) {
        body["temperature"] = serde_json::json!(t.clamp(0.0, 2.0));
    }
    if req.json_schema.is_some() {
        body["response_format"] = serde_json::json!({"type": "json_object"});
    }
    if stream {
        body["stream"] = true.into();
        body["stream_options"] = serde_json::json!({"include_usage": true});
    }
    Ok(body)
}

fn usage_of(v: &serde_json::Value) -> Option<Usage> {
    let u = v.get("usage").filter(|u| u.is_object())?;
    Some(Usage {
        calls: 1,
        input: u["prompt_tokens"].as_u64().unwrap_or(0),
        output: u["completion_tokens"].as_u64().unwrap_or(0),
        reasoning: u["completion_tokens_details"]["reasoning_tokens"]
            .as_u64()
            .unwrap_or(0),
        ..Usage::default()
    })
}

/// The answer of a whole (not streamed) response.
fn whole_answer(v: &serde_json::Value, structured: bool) -> Result<LlmOutput, LlmError> {
    let usage = usage_of(v);
    let choice = &v["choices"][0];
    let text = choice["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let finish = choice["finish_reason"].as_str().unwrap_or("");
    finished(text, finish, usage, structured)
}

fn finished(
    text: String,
    finish: &str,
    usage: Option<Usage>,
    structured: bool,
) -> Result<LlmOutput, LlmError> {
    if finish == "content_filter" {
        return Err(LlmError::Refused(
            "Gnani의 내용 필터가 답을 막았습니다(content_filter)".to_string(),
        )
        .with_usage(usage));
    }
    // JSON asked for by a schema, cut part way: half an object.
    if structured && finish == "length" && !text.is_empty() {
        return Err(LlmError::NoAnswer(crate::llm::JSON_CUT.to_string(), usage));
    }
    if !text.is_empty() {
        return Ok(LlmOutput { text, usage }.cut_if(finish == "length"));
    }
    if finish == "length" {
        return Err(LlmError::NoAnswer(
            "출력 한도에 닿아 답이 비었습니다. 추론도 한도를 씁니다 — 최대 토큰을 늘리거나 추론 깊이를 낮추세요"
                .to_string(),
            usage,
        ));
    }
    Err(LlmError::BadResponse(
        "응답에 텍스트가 없습니다".to_string(),
    ))
}

impl LlmClient for GnaniClient {
    fn name(&self) -> &str {
        "gnani"
    }

    /// No effort sends `reasoning_effort: none` already; asking again with low effort
    /// would think more, not less.
    fn thinks_least(&self, req: &LlmRequest) -> bool {
        matches!(req.effort.as_deref(), None | Some("low"))
    }

    fn supports_tools(&self) -> bool {
        true
    }

    fn generate_full(&self, req: &LlmRequest) -> Result<LlmOutput, LlmError> {
        let body = chat_body(req, false)?;
        let held = self.post(&body, &|| false)?;
        let v: serde_json::Value = held
            .resp
            .json()
            .map_err(|e| LlmError::BadResponse(crate::llm::trim_error(&e.to_string())))?;
        whole_answer(&v, req.json_schema.is_some())
    }

    /// Server-sent events; a failure part way arrives as one `{"error": …}` event and the
    /// stream ends without `[DONE]`, which is a failure even if text came first.
    fn generate_stream(
        &self,
        req: &LlmRequest,
        on_delta: &mut dyn FnMut(&str) -> bool,
    ) -> Result<LlmOutput, LlmError> {
        let body = chat_body(req, true)?;
        let on_delta = std::cell::RefCell::new(on_delta);
        let held = self.post(&body, &|| !(on_delta.borrow_mut())(""))?;
        let Held { resp, turn } = held;
        let event_stream = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        if !event_stream {
            let v: serde_json::Value = resp
                .json()
                .map_err(|e| LlmError::BadResponse(crate::llm::trim_error(&e.to_string())))?;
            drop(turn);
            let out = whole_answer(&v, req.json_schema.is_some())?;
            if !(on_delta.borrow_mut())(&out.text) {
                return Err(LlmError::Cancelled);
            }
            return Ok(out);
        }
        let mut text = String::new();
        let mut usage = None;
        let mut finish = String::new();
        let said_done = crate::llm::read_sse(resp, |data| {
            let v: serde_json::Value = serde_json::from_str(data)
                .map_err(|e| LlmError::BadResponse(crate::llm::trim_error(&e.to_string())))?;
            if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
                let msg = err["message"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| err.to_string());
                return Err(crate::llm::mid_stream_error(err, &msg));
            }
            if v.get("detail").is_some_and(|d| !d.is_null()) {
                return Err(LlmError::BadResponse(speech::error_text(data)));
            }
            if let Some(u) = usage_of(&v) {
                usage = Some(u);
            }
            let choice = &v["choices"][0];
            match choice["delta"]["content"]
                .as_str()
                .filter(|p| !p.is_empty())
            {
                Some(piece) => {
                    text.push_str(piece);
                    if !(on_delta.borrow_mut())(piece) {
                        return Err(LlmError::Cancelled);
                    }
                }
                // Reasoning, tool and usage chunks carry no answer: still a chance to stop.
                None => {
                    if !(on_delta.borrow_mut())("") {
                        return Err(LlmError::Cancelled);
                    }
                }
            }
            if let Some(f) = choice["finish_reason"].as_str() {
                finish = f.to_string();
            }
            Ok(true)
        })?;
        drop(turn);
        if !said_done {
            return Err(LlmError::Transport(
                "응답 스트림이 끝나기 전에 끊겼습니다".to_string(),
            ));
        }
        let structured = req.json_schema.is_some();
        finished(text.trim().to_string(), &finish, usage, structured)
    }

    fn chat_tools(
        &self,
        req: &LlmRequest,
        steps: &[ToolStep],
        tools: &[ToolSpec],
    ) -> Result<ToolTurn, LlmError> {
        let mut body = chat_body(req, false)?;
        if let Some(messages) = body["messages"].as_array_mut() {
            for step in steps {
                match step {
                    ToolStep::Model(raw) => messages.push(raw.clone()),
                    ToolStep::Results(outs) => {
                        for o in outs {
                            messages.push(serde_json::json!({
                                "role": "tool",
                                "tool_call_id": o.call.id,
                                "content": o.content,
                            }));
                        }
                    }
                }
            }
        }
        body["tools"] = tools
            .iter()
            .map(|t| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": if t.schema.get("type").and_then(|v| v.as_str()) == Some("object") {
                            t.schema.clone()
                        } else {
                            serde_json::json!({"type": "object", "properties": {}})
                        },
                    }
                })
            })
            .collect::<Vec<_>>()
            .into();
        body["tool_choice"] = "auto".into();
        let held = self.post(&body, &|| false)?;
        let v: serde_json::Value = held
            .resp
            .json()
            .map_err(|e| LlmError::BadResponse(crate::llm::trim_error(&e.to_string())))?;
        let msg = &v["choices"][0]["message"];
        if !msg.is_object() {
            return Err(LlmError::BadResponse("choices가 비어 있습니다".to_string()));
        }
        let mut calls = Vec::new();
        for c in msg["tool_calls"].as_array().into_iter().flatten() {
            let args = c["function"]["arguments"].as_str().unwrap_or("{}");
            let args = if args.trim().is_empty() { "{}" } else { args };
            calls.push(ToolCall {
                id: c["id"].as_str().unwrap_or_default().to_string(),
                name: c["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                args: serde_json::from_str(args)
                    .unwrap_or_else(|_| serde_json::Value::String(args.to_string())),
            });
        }
        // Sent back with only the documented fields (its `reasoning` would be refused).
        let mut raw = serde_json::json!({
            "role": "assistant",
            "content": msg["content"].as_str().unwrap_or(""),
        });
        if let Some(tc) = msg.get("tool_calls").filter(|t| t.is_array()) {
            raw["tool_calls"] = tc.clone();
        }
        Ok(ToolTurn {
            text: msg["content"].as_str().unwrap_or("").trim().to_string(),
            calls,
            raw,
            stop: v["choices"][0]["finish_reason"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            usage: usage_of(&v),
        })
    }
}

// ── Text to speech ─────────────────────────────────────────────────

/// `text` in pieces of at most `max` characters, cut after a sentence end where there is
/// one in the piece, else at a space, else at a character (never inside one).
pub fn split_text(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if rest.chars().count() <= max {
            out.push(rest.to_string());
            break;
        }
        // Byte index just past the `max`-th character.
        let limit = rest.char_indices().nth(max).map_or(rest.len(), |(i, _)| i);
        let window = &rest[..limit];
        let sentence = window
            .char_indices()
            // Danda and double danda end Hindi sentences (escaped: the UI fonts lack them).
            .filter(|(_, c)| {
                matches!(
                    c,
                    '.' | '!' | '?' | '\u{0964}' | '\u{0965}' | '\n' | '\u{3002}'
                )
            })
            .map(|(i, c)| i + c.len_utf8())
            .rfind(|&end| end > limit / 3);
        let space = || {
            window
                .char_indices()
                .filter(|(_, c)| c.is_whitespace())
                .map(|(i, _)| i)
                .rfind(|&i| i > 0)
        };
        let cut = sentence.or_else(space).unwrap_or(limit);
        let piece = rest[..cut].trim();
        if !piece.is_empty() {
            out.push(piece.to_string());
        }
        rest = rest[cut..].trim_start();
    }
    out
}

/// The body of one speech request.
pub fn tts_body(cfg: &GnaniSpeech, text: &str) -> serde_json::Value {
    let mut cfg = cfg.clone();
    cfg.sanitize();
    let mut body = serde_json::json!({
        "text": text,
        "model": cfg.tts_model,
        "voice": cfg.tts_voice,
        "language": cfg.tts_language,
        "audio_config": {
            "sample_rate": TTS_RATE,
            "num_channels": 1,
            "sample_width": 2,
            "encoding": "linear_pcm",
            "container": "wav",
        },
    });
    if (cfg.tts_speed - 1.0).abs() > f32::EPSILON {
        body["speed"] = serde_json::json!(cfg.tts_speed);
    }
    body
}

/// Reads `text` out with Gnani: one request per piece, the pieces' samples joined into one
/// WAV. `progress(done, of)` after each piece; a cancel stops between pieces.
#[allow(clippy::too_many_arguments)]
pub fn speak(
    base: &str,
    key: &str,
    cfg: &GnaniSpeech,
    text: &str,
    timeout: Duration,
    stop: &dyn Fn() -> bool,
    gate: &Gate,
    pace: Pace,
    progress: &dyn Fn(usize, usize),
) -> Result<Vec<u8>, JobError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(JobError::Other("읽을 글이 없습니다".to_string()));
    }
    if text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)) {
        return Err(JobError::Other(
            "Gnani 음성은 한국어를 읽지 못합니다 — 이 노드의 음성 엔진을 Windows 음성으로 바꾸세요"
                .to_string(),
        ));
    }
    let total = text.chars().count();
    if total > TTS_MAX_CHARS {
        return Err(JobError::Other(format!(
            "Gnani 음성으로 읽을 글이 너무 깁니다 ({total}자, {TTS_MAX_CHARS}자까지) — 나누어 실행하세요"
        )));
    }
    let base = speech::check_base(base, "Gnani")?;
    let url = format!("{base}/api/v1/tts/inference");
    let client = crate::http::api_client(timeout.min(Duration::from_secs(300)))
        .map_err(JobError::Network)?;
    let secrets = vec![key.to_string()];
    let deadline = Instant::now() + timeout;
    let pieces = split_text(text, TTS_PIECE_CHARS);
    let mut wavs = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.iter().enumerate() {
        if stop() {
            return Err(JobError::Cancelled);
        }
        let body = tts_body(cfg, piece);
        let t = Try {
            gate: Some(gate),
            pace,
            deadline,
            stop,
            secrets: &secrets,
            final_codes: &[],
        };
        // Not a try the run repeats once a piece is there: it bought them all again.
        let bytes = speech::send(&t, &mut || {
            Ok(client.post(&url).header("X-API-Key-ID", key).json(&body))
        })
        .and_then(|held| {
            let read = held.resp.bytes();
            read.map_err(|e| speech::send_failed(e, &secrets))
        })
        .map_err(|e| crate::voice::late(e, i > 0))?
        .to_vec();
        let info = speech::wav_info_bytes(&bytes)
            .map_err(|e| JobError::Parse(format!("{}번째 조각이 WAV가 아닙니다: {e}", i + 1)))?;
        if info.rate != TTS_RATE || info.channels != 1 || info.bits != 16 {
            return Err(JobError::Parse(format!(
                "{}번째 조각의 형식이 요청과 다릅니다 ({} Hz·{}채널·{}비트)",
                i + 1,
                info.rate,
                info.channels,
                info.bits
            )));
        }
        wavs.push(bytes);
        progress(i + 1, pieces.len());
    }
    speech::concat_wavs(&wavs).map_err(JobError::Parse)
}

// ── Speech to text ─────────────────────────────────────────────────

/// How a recording goes to Gnani.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// `POST /stt/v3`: a WAV of at most 30 s and 10 MB, no speakers.
    Rest,
    /// A batch job with the file in the request (at most 10 MB).
    Batch,
    /// A batch job with the file sent to a presigned address (up to 5 GiB).
    Presigned,
}

/// The route for `path`: the short API only when the WAV header says it fits.
pub fn route(path: &Path, diarize: bool) -> Result<Route, JobError> {
    let name = speech::file_label(path);
    let ext = speech::extension(&path.display().to_string());
    if !BATCH_FORMATS.contains(&ext.as_str()) {
        return Err(JobError::Other(format!(
            "{name}: Gnani가 받지 않는 형식입니다 (wav·mp3·mp4·flac·ogg·opus·m4a·aac·webm·amr)"
        )));
    }
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    if size > STT_MAX_BYTES {
        return Err(JobError::Other(format!("{name}: 5GB보다 큽니다")));
    }
    let short_wav = ext == "wav"
        && size <= STT_MULTIPART_BYTES
        && speech::wav_info_file(path).is_ok_and(|i| i.seconds() <= STT_REST_SECONDS);
    Ok(if short_wav && !diarize {
        Route::Rest
    } else if size <= STT_MULTIPART_BYTES {
        Route::Batch
    } else {
        Route::Presigned
    })
}

/// The batch job's settings.
pub fn batch_config(cfg: &GnaniSpeech, diarize: bool, keywords: &[String]) -> serde_json::Value {
    let mut cfg = cfg.clone();
    cfg.sanitize();
    let v3 = cfg.stt_model == "prisma-v3.0";
    let mut c = serde_json::json!({
        "model": cfg.stt_model,
        "language_code": cfg.stt_language,
        "mode": "transcribe",
        "with_diarization": diarize,
    });
    if diarize {
        c["num_speakers"] = cfg.speakers.into();
    }
    if v3 {
        c["format"] = cfg.stt_format.clone().into();
        if !keywords.is_empty() {
            c["keyterms"] = keywords
                .iter()
                .take(200)
                .cloned()
                .collect::<Vec<_>>()
                .into();
        }
    }
    c
}

/// Transcribes one recording with Gnani.
pub fn transcribe(
    ctx: &Ctx<'_>,
    base: &str,
    key: &str,
    cfg: &GnaniSpeech,
    gate: &Gate,
    path: &Path,
) -> Result<Heard, JobError> {
    let base = speech::check_base(base, "Gnani")?;
    let mut cfg = cfg.clone();
    cfg.sanitize();
    let secrets = ctx.secrets_with(key);
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let client = crate::http::api_client(speech::upload_time(size)).map_err(JobError::Network)?;
    let t = Try {
        gate: Some(gate),
        pace: ctx.pace,
        deadline: ctx.deadline,
        stop: ctx.stop,
        secrets: &secrets,
        final_codes: &[],
    };
    let ext = speech::extension(&path.display().to_string());
    let mime = speech::mime_of(&ext);
    match route(path, ctx.diarize)? {
        Route::Rest => {
            (ctx.progress)(format!("{} · Gnani", speech::file_label(path)));
            let v3 = cfg.stt_model == "prisma-v3.0";
            let held = speech::send(&t, &mut || {
                let mut mp = speech::Multipart::new()
                    .file("audio_file", path, mime, 0, size)
                    .text("language_code", &cfg.stt_language);
                if v3 {
                    mp = mp
                        .text("model", &cfg.stt_model)
                        .text("format", &cfg.stt_format);
                }
                let (ctype, body) = mp.body()?;
                Ok(client
                    .post(format!("{base}/stt/v3"))
                    .header("X-API-Key-ID", key)
                    .header("content-type", ctype)
                    .body(body))
            })?;
            let v = speech::json_of(held, &secrets)?;
            if v["success"] == false {
                return Err(JobError::Other(speech::error_line(
                    &v.to_string(),
                    &secrets,
                )));
            }
            Ok(Heard {
                text: v["transcript"].as_str().unwrap_or("").trim().to_string(),
                seconds: speech::wav_info_file(path).ok().map(|i| i.seconds()),
                ..Heard::default()
            })
        }
        route => batch(
            ctx,
            &t,
            &client,
            &base,
            key,
            &cfg,
            path,
            route == Route::Presigned,
        ),
    }
}

/// A batch job: create (with the file, or for a presigned upload), start, wait, read.
#[allow(clippy::too_many_arguments)]
fn batch(
    ctx: &Ctx<'_>,
    t: &Try<'_, '_>,
    client: &reqwest::blocking::Client,
    base: &str,
    key: &str,
    cfg: &GnaniSpeech,
    path: &Path,
    presigned: bool,
) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = speech::extension(&path.display().to_string());
    let config = batch_config(cfg, ctx.diarize, &ctx.keywords);
    (ctx.progress)(format!(
        "{name} · Gnani · {}",
        crate::i18n::t(ctx.lang, "올리는 중")
    ));
    let created = if presigned {
        let body = serde_json::json!({
            "config": config,
            "source": {"type": "direct_upload_url", "files": [{"filename": name}]},
        });
        let held = speech::send(t, &mut || {
            Ok(client
                .post(format!("{base}/stt/v3/batch/v2/jobs"))
                .header("X-API-Key-ID", key)
                .json(&body))
        })?;
        speech::json_of(held, t.secrets)?
    } else {
        let held = speech::send(t, &mut || {
            let (ctype, body) = speech::Multipart::new()
                .json("config", &config)
                .file("files", path, speech::mime_of(&ext), 0, size)
                .body()?;
            Ok(client
                .post(format!("{base}/stt/v3/batch/jobs"))
                .header("X-API-Key-ID", key)
                .header("content-type", ctype)
                .body(body))
        })?;
        speech::json_of(held, t.secrets)?
    };
    let job = created["job_id"]
        .as_str()
        .filter(|j| {
            !j.is_empty()
                && j.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(|| JobError::Parse("Gnani가 작업 번호(job_id)를 주지 않았습니다".to_string()))?
        .to_string();
    // From here the job is Gnani's (and billed): a stop, or giving up on it, also stops it
    // on Gnani's side, and a failure carries its number.
    let state = std::cell::Cell::new(JobState::Running);
    let result = run_job(
        ctx,
        t,
        client,
        base,
        key,
        &job,
        presigned.then_some(&created),
        path,
        &state,
    );
    if let Err(e) = &result
        && state.get() == JobState::Running
    {
        let reason = match e {
            JobError::Cancelled => "cancelled by user",
            JobError::Timeout => "timed out in Symphony Canvas",
            _ => "gave up in Symphony Canvas",
        };
        let quick = Try {
            gate: t.gate,
            pace: Pace {
                max_retries: 1,
                ..t.pace
            },
            deadline: Instant::now() + Duration::from_secs(30),
            stop: &|| false,
            secrets: t.secrets,
            final_codes: &[],
        };
        let body = serde_json::json!({"reason": reason});
        let _ = speech::send(&quick, &mut || {
            Ok(client
                .post(format!("{base}/stt/v3/batch/jobs/{job}/cancel"))
                .header("X-API-Key-ID", key)
                .json(&body))
        });
    }
    match result {
        // Gnani's own word on a failed job says it all.
        Err(e) if state.get() == JobState::Failed => Err(e),
        other => other.map_err(|e| speech::after_accept(e, &name, "Gnani", &job)),
    }
}

/// Where a batch job stands, as far as this app saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobState {
    /// It may still run (and bill) on Gnani's side.
    Running,
    /// It finished; the transcript is there to fetch.
    Done,
    /// Gnani said it failed or was cancelled.
    Failed,
}

#[allow(clippy::too_many_arguments)]
fn run_job(
    ctx: &Ctx<'_>,
    t: &Try<'_, '_>,
    client: &reqwest::blocking::Client,
    base: &str,
    key: &str,
    job: &str,
    upload: Option<&serde_json::Value>,
    path: &Path,
    state: &std::cell::Cell<JobState>,
) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    if let Some(created) = upload {
        let url = created["uploads"][0]["url"]
            .as_str()
            .ok_or_else(|| JobError::Parse("Gnani가 올릴 주소를 주지 않았습니다".to_string()))?
            .to_string();
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        // A presigned address: no key goes there (it is another host).
        let plain =
            crate::http::shared_client(speech::upload_time(size)).map_err(JobError::Network)?;
        let put = Try {
            gate: None,
            final_codes: &[],
            ..*t
        };
        speech::send(&put, &mut || {
            Ok(plain.put(&url).body(speech::file_body(path, 0, size)?))
        })?;
    }
    speech::send(t, &mut || {
        Ok(client
            .post(format!("{base}/stt/v3/batch/jobs/{job}/start"))
            .header("X-API-Key-ID", key))
    })?;
    // A status check is small: one that hangs is asked again, not waited on for as long
    // as the upload could take.
    let poller = crate::http::api_client(Duration::from_secs(120)).map_err(JobError::Network)?;
    loop {
        let v = speech::poll(t, &mut || {
            Ok(poller
                .get(format!("{base}/stt/v3/batch/jobs/{job}"))
                .header("X-API-Key-ID", key))
        })?;
        let status = v["status"].as_str().unwrap_or("").to_string();
        let p = &v["progress"];
        let percent = p["percent"].as_f64().or_else(|| {
            let total = p["total_files"].as_f64()?;
            (total > 0.0).then(|| 100.0 * p["completed_files"].as_f64().unwrap_or(0.0) / total)
        });
        (ctx.progress)(match percent {
            Some(pc) => format!("{name} · Gnani · {status} {pc:.0}%"),
            None => format!("{name} · Gnani · {status}"),
        });
        match status.as_str() {
            "COMPLETED" | "PARTIAL_FAILURE" => {
                state.set(JobState::Done);
                break;
            }
            "FAILED" | "START_FAILED" | "CANCELLED" => {
                state.set(JobState::Failed);
                let why = v["cancel_reason"]
                    .as_str()
                    .or_else(|| v["error_message"].as_str())
                    .or_else(|| v["error"]["message"].as_str())
                    .unwrap_or("");
                return Err(JobError::Other(
                    speech::scrub(
                        &format!("{name}: Gnani 작업이 실패했습니다 ({status}) {why}"),
                        t.secrets,
                    )
                    .trim()
                    .to_string(),
                ));
            }
            _ => speech::pause(ctx.pace.poll_gnani, ctx.deadline, ctx.stop)?,
        }
    }
    let files = speech::poll(t, &mut || {
        Ok(poller
            .get(format!(
                "{base}/stt/v3/batch/jobs/{job}/files?status=COMPLETED"
            ))
            .header("X-API-Key-ID", key))
    })?;
    let done: Vec<&serde_json::Value> = files["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| f["status"].as_str().is_none_or(|s| s == "COMPLETED"))
                .collect()
        })
        .unwrap_or_default();
    let Some(file) = done.first() else {
        return Err(JobError::Other(format!(
            "{name}: Gnani 작업이 끝났지만 완성된 녹취가 없습니다 (일부 실패)"
        )));
    };
    let url = file["transcript_url"]
        .as_str()
        .ok_or_else(|| JobError::Parse("녹취 주소(transcript_url)가 없습니다".to_string()))?;
    // A presigned address, fetched without the key.
    let plain = crate::http::shared_client(Duration::from_secs(120)).map_err(JobError::Network)?;
    let get = Try {
        gate: None,
        final_codes: &[],
        ..*t
    };
    let doc = speech::poll(&get, &mut || Ok(plain.get(url)))?;
    let segments = doc["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let speaker = match &s["speaker_id"] {
                serde_json::Value::String(id) if !id.is_empty() => Some(id.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            (speaker, s["text"].as_str().unwrap_or("").trim().to_string())
        })
        .collect();
    Ok(Heard {
        text: doc["full_transcript"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string(),
        segments,
        seconds: doc["duration_seconds"].as_f64().or_else(|| {
            file["duration_seconds"]
                .as_str()
                .and_then(|s| s.parse().ok())
        }),
        ..Heard::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::fake::{Fake, Reply, TempDir};
    use serde_json::json;

    fn leak_gate(ms: u64) -> &'static Gate {
        Box::leak(Box::new(Gate::new(Duration::from_millis(ms))))
    }

    fn client(base: &str) -> GnaniClient {
        GnaniClient {
            endpoint: format!("{base}/v1/chat/completions"),
            api_key: Some("GNANI-KEY-123".into()),
            timeout: Duration::from_secs(10),
            gate: leak_gate(10),
            pace: Pace::FAST,
        }
    }

    fn req(prompt: &str) -> LlmRequest {
        LlmRequest::new(prompt.into(), Vec::new(), LLM_MODEL.into())
    }

    /// The key travels as `X-API-Key-ID`; no field Gnani does not document is sent (it
    /// answers those with 400), and thinking is off unless the node asks for it.
    #[test]
    fn the_request_carries_the_key_header_and_only_documented_fields() {
        let fake = Fake::start(|_| {
            Reply::json(
                200,
                json!({"choices":[{"message":{"content":"안녕","reasoning":"r"},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7}}),
            )
        });
        let c = client(&fake.base);
        let out = c
            .generate_full(&req("hi").with_options(Some(3.0), Some(99_999), "sys".into()))
            .unwrap();
        assert_eq!(out.text, "안녕", "reasoning is not the answer");
        assert_eq!(out.usage.unwrap().output, 2);
        let r = &fake.requests()[0];
        assert_eq!(r.path, "/v1/chat/completions");
        assert_eq!(r.header("x-api-key-id"), Some("GNANI-KEY-123"));
        assert_eq!(r.header("authorization"), None);
        let body = r.json();
        let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
        let allowed = [
            "model",
            "messages",
            "stream",
            "stream_options",
            "max_tokens",
            "temperature",
            "top_p",
            "stop",
            "seed",
            "reasoning_effort",
            "tools",
            "tool_choice",
            "parallel_tool_calls",
            "response_format",
        ];
        assert!(
            keys.iter().all(|k| allowed.contains(&k.as_str())),
            "{keys:?}"
        );
        assert!(body.get("thinking").is_none());
        assert_eq!(body["reasoning_effort"], "none");
        assert_eq!(body["max_tokens"], MAX_OUTPUT);
        assert_eq!(body["temperature"], 2.0);
        assert_eq!(body["model"], "evon-v3.5");
        // A node asking for depth thinks; max is high.
        let deep = chat_body(&req("x").with_effort(Some("max")), false).unwrap();
        assert_eq!(deep["reasoning_effort"], "high");
        assert!(c.thinks_least(&req("x")));
        assert!(!c.thinks_least(&req("x").with_effort(Some("high"))));
        // A schema becomes JSON mode plus an instruction.
        let schema = chat_body(&req("x").with_schema(json!({"type":"object"})), true).unwrap();
        assert_eq!(schema["response_format"]["type"], "json_object");
        assert_eq!(schema["stream_options"]["include_usage"], true);
        assert!(
            chat_body(
                &req("x").with_images(vec![crate::llm::ImageInput {
                    media_type: "image/png".into(),
                    label: String::new(),
                    data: "AA==".into()
                }]),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_stream_answers_and_a_stream_cut_by_an_error_fails() {
        let fake = Fake::start(|r| {
            let prompt = r.json()["messages"][0]["content"]
                .as_str()
                .unwrap_or("")
                .to_string();
            match prompt.as_str() {
                "ok" => Reply::sse(&[
                    r#"{"choices":[{"delta":{"reasoning":"hmm"}}]}"#,
                    r#"{"choices":[{"delta":{"content":"안"}}]}"#,
                    r#"{"choices":[{"delta":{"content":"녕"},"finish_reason":"stop"}]}"#,
                    r#"{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#,
                    "[DONE]",
                ]),
                "error" => Reply::sse(&[
                    r#"{"choices":[{"delta":{"content":"부분"}}]}"#,
                    r#"{"error":{"message":"upstream died","type":"server_error","param":null,"code":"model_overloaded"}}"#,
                ]),
                "length" => Reply::sse(&[
                    r#"{"choices":[{"delta":{"reasoning":"..."},"finish_reason":"length"}]}"#,
                    r#"{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":16000}}"#,
                    "[DONE]",
                ]),
                _ => Reply::sse(&[
                    r#"{"choices":[{"delta":{"content":"끊김"},"finish_reason":"stop"}]}"#,
                ]),
            }
        });
        let c = client(&fake.base);
        let mut seen = String::new();
        let out = c
            .generate_stream(&req("ok"), &mut |p| {
                seen.push_str(p);
                true
            })
            .unwrap();
        assert_eq!((out.text.as_str(), seen.as_str()), ("안녕", "안녕"));
        assert_eq!(out.usage.unwrap().input, 3);
        let err = c.generate_stream(&req("error"), &mut |_| true).unwrap_err();
        assert!(format!("{err}").contains("upstream died"), "{err}");
        let err = c.generate_stream(&req("cut"), &mut |_| true).unwrap_err();
        assert!(
            matches!(err, LlmError::Transport(_)),
            "no [DONE] is a failure: {err:?}"
        );
        let err = c
            .generate_stream(&req("length"), &mut |_| true)
            .unwrap_err();
        assert!(
            matches!(err, LlmError::NoAnswer(_, Some(u)) if u.output == 16000),
            "{err:?}"
        );
        // Cancelled while reading.
        let err = c.generate_stream(&req("ok"), &mut |_| false).unwrap_err();
        assert_eq!(err, LlmError::Cancelled);
    }

    #[test]
    fn tool_calls_come_back_and_go_back_with_documented_fields_only() {
        let fake = Fake::start(|_| {
            Reply::json(
                200,
                json!({"choices":[{"message":{"content":"","reasoning":"r","tool_calls":[
                {"id":"c1","type":"function","function":{"name":"s__echo","arguments":"{\"x\":1}"}}]},
                "finish_reason":"tool_calls"}]}),
            )
        });
        let c = client(&fake.base);
        let tools = [ToolSpec {
            name: "s__echo".into(),
            description: "d".into(),
            schema: json!({"type":"object","properties":{}}),
        }];
        let turn = c.chat_tools(&req("go"), &[], &tools).unwrap();
        assert_eq!(turn.calls[0].args, json!({"x":1}));
        assert!(turn.raw.get("reasoning").is_none());
        assert_eq!(
            fake.requests()[0].json()["tools"][0]["function"]["name"],
            "s__echo"
        );
    }

    /// The key is never part of an error, even when the server echoes it.
    #[test]
    fn errors_never_carry_the_key() {
        let fake = Fake::start(|r| {
            let k = r.header("x-api-key-id").unwrap_or("").to_string();
            Reply::json(
                401,
                json!({"error":{"message":format!("bad key {k}"),"code":"MISSING_API_KEY"}}),
            )
        });
        let err = client(&fake.base).generate_full(&req("x")).unwrap_err();
        let text = format!("{err}");
        assert!(
            !text.contains("GNANI-KEY-123") && text.contains("MISSING_API_KEY"),
            "{text}"
        );
    }

    #[test]
    fn speech_text_is_split_at_boundaries_and_never_inside_a_character() {
        let s = "First sentence here. Second one is longer! Third?";
        let parts = split_text(s, 25);
        assert_eq!(parts[0], "First sentence here.");
        assert!(parts.iter().all(|p| p.chars().count() <= 25), "{parts:?}");
        let hindi = "नमस्ते दुनिया। ".repeat(400);
        let parts = split_text(&hindi, TTS_PIECE_CHARS);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.chars().count() <= TTS_PIECE_CHARS));
        assert!(parts.iter().all(|p| p.ends_with('।')), "cut at the danda");
        // No space at all: a hard cut, at a character.
        let long = "가".repeat(30);
        let parts = split_text(&long, 7);
        assert_eq!(parts.concat(), long);
        assert!(parts.iter().all(|p| p.chars().count() <= 7));
    }

    /// Two pieces come back as two WAVs and are saved as one; a piece of another rate is
    /// refused; Korean is refused before anything is sent.
    #[test]
    fn speech_pieces_join_into_one_valid_wav() {
        let fake = Fake::start(|r| {
            let text = r.json()["text"].as_str().unwrap_or("").to_string();
            let rate = if text.starts_with("odd") {
                16_000
            } else {
                24_000
            };
            Reply::bytes(200, "audio/wav", crate::speech::fake::wav(rate, 0.1))
        });
        let cfg = GnaniSpeech::default();
        let gate = Gate::new(Duration::from_millis(5));
        let text = format!("{} {}", "word ".repeat(400), "tail.".repeat(10));
        let steps = std::sync::Mutex::new(Vec::new());
        let wav = speak(
            &fake.base,
            "K-1234",
            &cfg,
            &text,
            Duration::from_secs(20),
            &|| false,
            &gate,
            Pace::FAST,
            &|d, n| steps.lock().unwrap().push((d, n)),
        )
        .unwrap();
        let info = speech::wav_info_bytes(&wav).unwrap();
        assert!((info.seconds() - 0.2).abs() < 1e-6, "{}", info.seconds());
        assert_eq!(steps.lock().unwrap().last(), Some(&(2, 2)));
        let reqs = fake.requests();
        assert_eq!(reqs.len(), 2);
        let body = reqs[0].json();
        assert_eq!(reqs[0].path, "/api/v1/tts/inference");
        assert_eq!(reqs[0].header("x-api-key-id"), Some("K-1234"));
        assert_eq!(body["audio_config"]["sample_rate"], 24_000);
        assert_eq!(body["audio_config"]["container"], "wav");
        assert!(body.get("speed").is_none(), "1.0 is not sent");
        assert!(
            reqs.iter()
                .all(|r| r.json()["text"].as_str().unwrap().chars().count() <= 2048)
        );
        let odd = speak(
            &fake.base,
            "K",
            &cfg,
            "odd piece",
            Duration::from_secs(5),
            &|| false,
            &gate,
            Pace::FAST,
            &|_, _| {},
        );
        assert!(matches!(odd, Err(JobError::Parse(_))), "{odd:?}");
        let ko = speak(
            &fake.base,
            "K",
            &cfg,
            "안녕하세요",
            Duration::from_secs(5),
            &|| false,
            &gate,
            Pace::FAST,
            &|_, _| {},
        );
        assert!(matches!(&ko, Err(JobError::Other(m)) if m.contains("한국어")));
        let long = "a ".repeat(TTS_MAX_CHARS);
        assert!(
            speak(
                &fake.base,
                "K",
                &cfg,
                &long,
                Duration::from_secs(5),
                &|| false,
                &gate,
                Pace::FAST,
                &|_, _| {}
            )
            .is_err()
        );
        assert_eq!(
            fake.requests().len(),
            3,
            "Korean and an over-long text sent nothing"
        );
        // A cancel stops between pieces.
        let n = std::sync::atomic::AtomicUsize::new(0);
        let stopped = speak(
            &fake.base,
            "K",
            &cfg,
            &text,
            Duration::from_secs(5),
            &|| n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 3,
            &gate,
            Pace::FAST,
            &|_, _| {},
        );
        assert_eq!(stopped.err(), Some(JobError::Cancelled));
    }

    #[test]
    fn r26_14_bought_pieces_are_not_bought_again() {
        let n = std::sync::atomic::AtomicUsize::new(0);
        let fake = Fake::start(move |_| {
            if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                Reply::bytes(200, "audio/wav", crate::speech::fake::wav(24_000, 0.1))
            } else {
                Reply::json(503, json!({"error":"busy"}))
            }
        });
        let gate = Gate::new(Duration::from_millis(5));
        let text = format!("{} {}", "word ".repeat(400), "tail.".repeat(10));
        let e = speak(
            &fake.base,
            "K",
            &GnaniSpeech::default(),
            &text,
            Duration::from_secs(20),
            &|| false,
            &gate,
            Pace::FAST,
            &|_, _| {},
        )
        .unwrap_err();
        // The busy piece is asked for again a few times, the first one is not.
        assert_eq!(fake.requests().len(), 2 + Pace::FAST.max_retries as usize);
        assert!(
            !e.is_retryable(),
            "the node is run again from piece 1: {e:?}"
        );
    }

    #[test]
    fn the_route_follows_the_wav_header() {
        let dir = TempDir::new("gnani_route");
        let short = dir.file("short.wav", &crate::speech::fake::wav(8_000, 30.0));
        let long = dir.file("long.wav", &crate::speech::fake::wav(8_000, 30.5));
        let mp3 = dir.file("talk.mp3", b"ID3fake");
        let txt = dir.file("notes.txt", b"x");
        assert_eq!(route(Path::new(&short), false).unwrap(), Route::Rest);
        assert_eq!(
            route(Path::new(&short), true).unwrap(),
            Route::Batch,
            "speakers need a batch"
        );
        assert_eq!(route(Path::new(&long), false).unwrap(), Route::Batch);
        assert_eq!(route(Path::new(&mp3), false).unwrap(), Route::Batch);
        assert!(route(Path::new(&txt), false).is_err());
        // Over 10 MB: the presigned upload.
        let big = dir.file("big.wav", &crate::speech::fake::wav(48_000, 120.0));
        assert_eq!(route(Path::new(&big), false).unwrap(), Route::Presigned);
    }
}
