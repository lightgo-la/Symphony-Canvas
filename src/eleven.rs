//! ElevenLabs: an audio node's text read in one of the account's voices or as a talk of two,
//! and recordings written down. One API key serves both. What the API takes and what it
//! costs is from its documentation of 2026-12-24.

use crate::llm::Usage;
use crate::picture::{key_of, paid_send_failed, spent};
use crate::run::JobError;
use crate::speech::{self, Pace, Try, WavInfo};
use crate::transcribe::{Ctx, Heard, iso639};
use crate::voice::{Line, Spoken, late, pieces, talk};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

pub const BASE: &str = "https://api.elevenlabs.io";
pub const KEY_ENV: &str = "ELEVENLABS_API_KEY";
/// Where a person makes a key.
pub const KEY_PAGE: &str = "https://elevenlabs.io/app/developers/api-keys";

/// Models that read, the default first.
pub const MODELS: [&str; 4] = [
    "eleven_v4",
    "eleven_v3",
    "eleven_multilingual_v2",
    "eleven_flash_v2_5",
];
/// Models that write recordings down, the default first.
pub const HEARING_MODELS: [&str; 2] = ["scribe_v3", "scribe_v2"];

/// This PC's ElevenLabs settings. The key is encrypted in the settings file. Neither it nor
/// the list of the account's voices (a cloned one may have a person's name) goes into a
/// saved or shared document.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ElevenConfig {
    #[serde(default = "base")]
    pub base_url: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub api_key: String,
    #[serde(default = "model")]
    pub model: String,
    /// The voice (its ID) of a node that picks none. Empty: the account's first.
    #[serde(default)]
    pub voice: String,
    /// The account's voices as they were last read.
    #[serde(default, deserialize_with = "crate::store::lenient_vec")]
    pub voices: Vec<Voice>,
    /// How steady the voice is, 0 to 1. None, here and for the speed: as the voice is set up
    /// at ElevenLabs.
    #[serde(default)]
    pub stability: Option<f32>,
    /// 0.7 to 1.2.
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default = "hearing_model")]
    pub stt_model: String,
}

fn base() -> String {
    BASE.to_string()
}
fn model() -> String {
    MODELS[0].to_string()
}
fn hearing_model() -> String {
    HEARING_MODELS[0].to_string()
}

impl Default for ElevenConfig {
    fn default() -> Self {
        Self {
            base_url: base(),
            api_key: String::new(),
            model: model(),
            voice: String::new(),
            voices: Vec::new(),
            stability: None,
            speed: None,
            stt_model: hearing_model(),
        }
    }
}

impl ElevenConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The key a call goes out with: the one typed, else the environment's.
    pub fn key(&self) -> Option<String> {
        let some = |k: &str| Some(k.trim().to_string()).filter(|k| !k.is_empty());
        some(&self.api_key).or_else(|| {
            // A test never spends the money of whoever runs it.
            let found = if cfg!(test) {
                None
            } else {
                std::env::var(KEY_ENV).ok()
            };
            some(&found?)
        })
    }

    /// Where the API is. A test that names no server of its own reaches none.
    fn address(&self) -> Result<String, JobError> {
        let base = speech::base_or(&self.base_url, BASE).trim();
        if cfg!(test) && base == BASE {
            return Ok("http://127.0.0.1:9".to_string());
        }
        speech::check_base(base, "ElevenLabs")
    }
}

/// An audio node's own choices for ElevenLabs' voices (their IDs).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ElevenOpts {
    /// Empty: the settings' voice.
    #[serde(default)]
    pub voice: String,
    /// The second speaker's voice: the text is then a talk of `name: words` lines.
    #[serde(default)]
    pub second: String,
}

impl ElevenOpts {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Acts what tags in the text say ([whispers], [laughs]) and reads a talk of several voices
/// in one go. It has no speed of its own, and three steps of steadiness.
pub fn acts(model: &str) -> bool {
    model.trim().starts_with("eleven_v")
}

/// USD for 1,000 characters read. None: a model this build has no price of.
pub fn usd_per_1000(model: &str) -> Option<f64> {
    match model.trim() {
        "eleven_v4" | "eleven_v3" | "eleven_multilingual_v2" => Some(0.08),
        "eleven_flash_v2_5" => Some(0.04),
        _ => None,
    }
}

pub fn reading_usd(model: &str, chars: u64) -> Option<f64> {
    usd_per_1000(model).map(|usd| usd * chars as f64 / 1000.0)
}

/// USD for a recording of `seconds`; `terms`: with words it should expect.
pub fn hearing_usd(seconds: f64, terms: bool) -> f64 {
    let an_hour = if terms { 0.25 } else { 0.20 };
    an_hour * seconds / 3600.0
}

// ── Errors and waiting ─────────────────────────────────────────────

/// Codes of a refusal that waiting does not change.
const FINAL: &[&str] = &["quota_exceeded", "insufficient_credits"];

/// The API's codes, and what the person can do about them.
const HINTS: [(&[&str], &str); 5] = [
    (
        &["invalid_api_key", "missing_api_key", "needs_authorization"],
        "ElevenLabs가 API 키를 받아들이지 않았습니다 — 키를 확인하세요",
    ),
    (FINAL, "ElevenLabs 크레딧이 모자랍니다"),
    (
        &["insufficient_permissions", "missing_permissions"],
        "ElevenLabs 키에 이 기능의 권한이 없습니다 — ElevenLabs의 API 키 화면에서 허용하세요",
    ),
    (
        &["voice_not_found", "invalid_voice_id"],
        "목소리를 찾지 못했습니다 — 설정에서 목소리를 다시 불러와 고르세요",
    ),
    (
        &[
            "voice_access_denied",
            "feature_not_available",
            "subscription_required",
            "paid_plan_required",
            "payment_required",
        ],
        "지금 ElevenLabs 요금제로는 쓸 수 없습니다 — 다른 목소리나 모델을 고르세요",
    ),
];

/// `e` with what to do about it before the API's own words.
fn explained(e: JobError) -> JobError {
    match e {
        JobError::ApiStatus(status, said) => {
            let hint = HINTS
                .iter()
                .find(|(codes, _)| codes.iter().any(|c| said.contains(c)));
            let said = match hint {
                Some((_, hint)) => format!("{hint} ({said})"),
                None => said,
            };
            JobError::ApiStatus(status, said)
        }
        other => other,
    }
}

/// An account makes only a few sounds at once and refuses the next (429, not billed): a
/// minute of asking again, for the nodes that run side by side.
fn patient(pace: Pace) -> Pace {
    Pace {
        max_retries: 30,
        ..pace
    }
}

// ── The account's voices ───────────────────────────────────────────

/// One voice of the account.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// What it is like, from its labels ("ko · female · young").
    #[serde(default)]
    pub about: String,
    /// The address of a sample to listen to. Empty: none.
    #[serde(default)]
    pub sample: String,
}

/// An ID that may go into an address.
fn usable(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Voice {
    fn read(v: &Value) -> Option<Voice> {
        let clean = |v: &Value| -> String {
            let text = v.as_str().unwrap_or("").replace(char::is_control, " ");
            text.trim().chars().take(60).collect()
        };
        let id = v["voice_id"].as_str().filter(|id| usable(id))?.to_string();
        let name = Some(clean(&v["name"])).filter(|n| !n.is_empty());
        let about: Vec<String> = ["language", "gender", "age", "accent"]
            .iter()
            .map(|label| clean(&v["labels"][label]).replace('_', " "))
            .filter(|t| !t.is_empty())
            .collect();
        let sample = v["preview_url"].as_str();
        Some(Voice {
            name: name.unwrap_or_else(|| id.clone()),
            about: about.join(" · "),
            sample: sample
                .filter(|url| url.starts_with("https://"))
                .unwrap_or("")
                .to_string(),
            id,
        })
    }
}

/// What a voice is called: its name, or the ID when `voices` does not have it.
pub fn name_of<'a>(voices: &'a [Voice], id: &'a str) -> &'a str {
    let known = voices.iter().find(|v| v.id == id);
    known.map_or(id, |v| v.name.as_str())
}

/// Voices kept: more make a list nobody looks through.
const MOST_VOICES: usize = 300;

/// The account's voices, those labelled with the language `lang` first: the first of all
/// reads for a person who has picked none.
pub fn voices(
    cfg: &ElevenConfig,
    key: &str,
    lang: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Voice>, JobError> {
    let base = cfg.address()?;
    let client = crate::http::api_client(Duration::from_secs(30)).map_err(JobError::Network)?;
    let secrets = vec![key.to_string()];
    let t = Try {
        gate: None,
        pace: Pace::for_app(),
        deadline: Instant::now() + Duration::from_secs(90),
        stop,
        secrets: &secrets,
        final_codes: FINAL,
    };
    let (mut first, mut rest): (Vec<Voice>, Vec<Voice>) = Default::default();
    let mut page = String::new();
    loop {
        let mut asked = vec![("page_size", "100")];
        if !page.is_empty() {
            asked.push(("next_page_token", &page));
        }
        let url = reqwest::Url::parse_with_params(&format!("{base}/v2/voices"), &asked)
            .map_err(|e| JobError::Other(e.to_string()))?;
        let sent = speech::send(&t, &mut || {
            Ok(client.get(url.clone()).header("xi-api-key", key))
        });
        let v = sent
            .and_then(|held| speech::json_of(held, &secrets))
            .map_err(explained)?;
        for one in v["voices"].as_array().into_iter().flatten() {
            let Some(voice) = Voice::read(one) else {
                continue;
            };
            if one["labels"]["language"].as_str() == Some(lang) {
                first.push(voice);
            } else {
                rest.push(voice);
            }
        }
        match v["next_page_token"].as_str() {
            Some(next)
                if v["has_more"] == true
                    && !next.is_empty()
                    && next != page
                    && first.len() + rest.len() < MOST_VOICES =>
            {
                page = next.to_string();
            }
            _ => break,
        }
    }
    first.append(&mut rest);
    first.truncate(MOST_VOICES);
    Ok(first)
}

// ── Reading ────────────────────────────────────────────────────────

/// Characters one request reads: what the API advises for a talk. Longer ones are taken too,
/// and lost whole when one fails.
pub const PIECE_CHARS: usize = 2_000;

/// An audio node's text for ElevenLabs to read.
pub struct Reading {
    pub cfg: ElevenConfig,
    pub key: Option<String>,
    pub opts: ElevenOpts,
    pub text: String,
}

impl Reading {
    pub fn run(
        &self,
        each: Duration,
        limit: Duration,
        stop: &dyn Fn() -> bool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Spoken, JobError> {
        let key = key_of(&self.key)?;
        let base = self.cfg.address()?;
        let text = self.text.trim();
        if text.is_empty() {
            return Err(JobError::Other("읽을 글이 없습니다".to_string()));
        }
        if let Some(why) = crate::media::too_long_to_speak(text) {
            return Err(JobError::Other(why));
        }
        let model = self.cfg.model.trim();
        let second = self.opts.second.trim();
        let (lines, other) = if second.is_empty() {
            let line = Line {
                speaker: None,
                text: text.to_string(),
            };
            (vec![line], None)
        } else {
            let (lines, [_, name]) = talk(text)?;
            (lines, Some(name))
        };
        let own = match self.opts.voice.trim() {
            "" => self.cfg.voice.trim(),
            own => own,
        };
        let own = if own.is_empty() {
            self.any_voice(key, stop)?
        } else {
            own.to_string()
        };
        for id in [own.as_str(), second] {
            if !id.is_empty() && !usable(id) {
                return Err(JobError::Other(format!(
                    "목소리 ID가 올바르지 않습니다: {id}"
                )));
            }
        }
        // A model that reads no talk in one go is sent each line by itself.
        let parts = if other.is_some() && !acts(model) {
            let alone = |line| pieces(vec![line], PIECE_CHARS);
            lines.into_iter().flat_map(alone).collect()
        } else {
            pieces(lines, PIECE_CHARS)
        };
        let client = crate::http::api_client(each).map_err(JobError::Network)?;
        let secrets = vec![key.to_string()];
        let t = Try {
            gate: None,
            pace: patient(Pace::for_app()),
            deadline: Instant::now() + limit,
            stop,
            secrets: &secrets,
            final_codes: FINAL,
        };
        let bill = |requests: usize, chars: u64| {
            let used = Usage {
                calls: requests as u64,
                ..Usage::default()
            };
            (
                (requests > 0).then_some(used),
                (requests > 0).then(|| reading_usd(model, chars)).flatten(),
            )
        };
        let mut wavs: Vec<Vec<u8>> = Vec::with_capacity(parts.len());
        let mut chars = 0;
        // The requests before this one: its voice goes on in their tone. v3 takes none, and
        // another speaker's are no use.
        let mut before: Vec<String> = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            progress(i, parts.len());
            let said: Vec<(&str, &str)> = part
                .iter()
                .map(|l| {
                    let voice = if l.speaker.is_some() && l.speaker == other {
                        second
                    } else {
                        own.as_str()
                    };
                    (voice, l.text.as_str())
                })
                .collect();
            let (url, body) = self.ask(&base, &said, &before);
            let sent = speech::send_or(
                &t,
                &mut || Ok(client.post(&url).header("xi-api-key", key).json(&body)),
                &|e| paid_send_failed(e, &secrets),
            )
            .and_then(|held| sound_of(held, &secrets));
            match sent {
                Ok((wav, id)) => {
                    wavs.push(wav);
                    chars += said
                        .iter()
                        .map(|(_, t)| t.chars().count() as u64)
                        .sum::<u64>();
                    if other.is_none() && model != "eleven_v3" {
                        before.extend(id);
                        before.drain(..before.len().saturating_sub(3));
                    }
                }
                Err(e) => {
                    let (used, cost) = bill(wavs.len(), chars);
                    return Err(spent(late(explained(e), used.is_some()), used, cost));
                }
            }
        }
        progress(parts.len(), parts.len());
        let (usage, cost) = bill(wavs.len(), chars);
        let wav = speech::concat_wavs(&wavs).map_err(|e| spent(JobError::Parse(e), usage, cost))?;
        Ok(Spoken { wav, usage, cost })
    }

    /// The account's first voice, for a person who has picked none anywhere.
    fn any_voice(&self, key: &str, stop: &dyn Fn() -> bool) -> Result<String, JobError> {
        let first = voices(&self.cfg, key, "", stop)?.into_iter().next();
        first
            .map(|v| v.id)
            .ok_or_else(|| JobError::Other(NO_VOICES.to_string()))
    }

    /// The address and the body of one request: `said` holds each voice with its words.
    fn ask(&self, base: &str, said: &[(&str, &str)], before: &[String]) -> (String, Value) {
        let model = self.cfg.model.trim();
        // To two places: 0.7 as the settings hold it is a little less, and refused.
        let set = |v: Option<f32>, from: f64, to: f64| {
            v.filter(|v| v.is_finite())
                .map(|v| (f64::from(v).clamp(from, to) * 100.0).round() / 100.0)
        };
        let mut tuned = serde_json::Map::new();
        if let Some(s) = set(self.cfg.stability, 0.0, 1.0) {
            let s = if acts(model) {
                (s * 2.0).round() / 2.0
            } else {
                s
            };
            tuned.insert("stability".into(), s.into());
        }
        if let [(voice, text)] = said {
            if let Some(s) = set(self.cfg.speed, 0.7, 1.2).filter(|_| !acts(model)) {
                tuned.insert("speed".into(), s.into());
            }
            let mut body = json!({"text": text, "model_id": model});
            if !tuned.is_empty() {
                body["voice_settings"] = tuned.into();
            }
            if !before.is_empty() {
                body["previous_request_ids"] = json!(before);
            }
            let url = format!("{base}/v1/text-to-speech/{voice}?output_format=pcm_24000");
            return (url, body);
        }
        let inputs: Vec<Value> = said
            .iter()
            .map(|(voice, text)| json!({"voice_id": voice, "text": text}))
            .collect();
        let mut body = json!({"inputs": inputs, "model_id": model});
        if !tuned.is_empty() {
            body["settings"] = tuned.into();
        }
        let url = format!("{base}/v1/text-to-dialogue?output_format=pcm_24000");
        (url, body)
    }
}

pub const NO_VOICES: &str =
    "ElevenLabs 계정에 쓸 수 있는 목소리가 없습니다 — ElevenLabs에서 목소리를 추가하세요";

/// An answer's sound as a WAV (it comes as bare samples), and the ID of its request.
fn sound_of(
    held: speech::Held<'_>,
    secrets: &[String],
) -> Result<(Vec<u8>, Option<String>), JobError> {
    let head = |name: &str| {
        let value = held.resp.headers().get(name)?;
        value.to_str().ok().map(str::to_string)
    };
    let (id, kind) = (head("request-id"), head("content-type").unwrap_or_default());
    let mut data = held
        .resp
        .bytes()
        .map_err(|e| paid_send_failed(e, secrets))?
        .to_vec();
    // A page or a message saved as samples would play as noise.
    let other = ["json", "text", "mpeg"].iter().any(|k| kind.contains(k));
    if data.starts_with(b"RIFF") && !other {
        return Ok((data, id));
    }
    // 16 bits a sample.
    data.truncate(data.len() / 2 * 2);
    if data.is_empty() || other {
        let why = if other { kind.as_str() } else { "NO_AUDIO" };
        return Err(JobError::Refused(format!(
            "소리를 만들지 않았습니다 ({why})"
        )));
    }
    let samples = WavInfo {
        format: 1,
        channels: 1,
        rate: 24_000,
        bits: 16,
        block_align: 2,
        data_start: 44,
        data_len: data.len() as u64,
    };
    let mut wav = speech::wav_header(&samples, samples.data_len);
    wav.append(&mut data);
    Ok((wav, id))
}

// ── Writing recordings down ────────────────────────────────────────

/// A recording must be smaller than this.
const MOST_BYTES: u64 = 5_000_000_000;

/// The words to expect that the API takes: 50 characters and five words at most, without
/// brackets. More than 100 of them have a price of their own.
fn terms(words: &[String]) -> Vec<&str> {
    words
        .iter()
        .map(|w| w.trim())
        .filter(|w| {
            !w.is_empty()
                && w.chars().count() <= 50
                && w.split_whitespace().count() <= 5
                && !w.contains(['<', '>', '{', '}', '[', ']', '\\'])
        })
        .take(100)
        .collect()
}

/// Whether the words a node's prompt lists make its recordings dearer.
pub fn has_terms(words: &[String]) -> bool {
    !terms(words).is_empty()
}

pub fn transcribe(
    ctx: &Ctx<'_>,
    cfg: &ElevenConfig,
    key: &str,
    path: &Path,
) -> Result<Heard, JobError> {
    let name = speech::file_label(path);
    let base = cfg.address()?;
    let size = std::fs::metadata(path)
        .map_err(|e| JobError::Other(format!("{name}: 파일을 찾지 못했습니다 ({e})")))?
        .len();
    if size >= MOST_BYTES {
        return Err(JobError::Other(format!(
            "{name}: ElevenLabs는 5GB까지 받습니다"
        )));
    }
    let known = speech::wav_info_file(path).ok().map(|i| i.seconds());
    let client = crate::http::api_client(speech::upload_time(size) + speech::answer_time(known))
        .map_err(JobError::Network)?;
    let kind = speech::mime_of(&speech::extension(&path.display().to_string()));
    let terms = terms(&ctx.keywords);
    let secrets = ctx.secrets_with(key);
    let t = Try {
        gate: None,
        pace: patient(ctx.pace),
        deadline: ctx.deadline,
        stop: ctx.stop,
        secrets: &secrets,
        final_codes: FINAL,
    };
    (ctx.progress)(format!("{name} · ElevenLabs"));
    let sent = speech::send_or(
        &t,
        &mut || {
            let mut form = speech::Multipart::new()
                .text("model_id", cfg.stt_model.trim())
                .text("diarize", if ctx.diarize { "true" } else { "false" })
                .text("tag_audio_events", "false");
            if let Some(lang) = iso639(&ctx.language) {
                form = form.text("language_code", &lang);
            }
            for term in &terms {
                form = form.text("keyterms", term);
            }
            let (ctype, body) = form.file("file", path, kind, 0, size).body()?;
            Ok(client
                .post(format!("{base}/v1/speech-to-text"))
                .header("xi-api-key", key)
                .header("content-type", ctype)
                .body(body))
        },
        &|e| paid_send_failed(e, &secrets),
    );
    let said = sent
        .and_then(|held| {
            let said = held.resp.text();
            said.map_err(|e| paid_send_failed(e, &secrets))
        })
        .map_err(explained)?;
    let v = serde_json::from_str(&said).map_err(|e| JobError::Parse(e.to_string()))?;
    Ok(heard(&v, known, !terms.is_empty()))
}

/// The transcript in the answer `v`, by speaker where it tells them apart.
fn heard(v: &Value, known: Option<f64>, terms: bool) -> Heard {
    let words = v["words"].as_array().map_or(&[][..], Vec::as_slice);
    let mut segments: Vec<(Option<String>, String)> = Vec::new();
    for word in words.iter().filter(|w| w["type"] != "audio_event") {
        let said = word["text"].as_str().unwrap_or("");
        let who = word["speaker_id"].as_str().map(str::to_string);
        match segments.last_mut() {
            // A space between two words may have no speaker of its own.
            Some((last, text)) if who.is_none() || *last == who => text.push_str(said),
            _ => segments.push((who, said.to_string())),
        }
    }
    let seconds = v["audio_duration_secs"]
        .as_f64()
        .or(known)
        .or_else(|| words.last().and_then(|w| w["end"].as_f64()));
    Heard {
        text: v["text"].as_str().unwrap_or("").to_string(),
        segments,
        seconds,
        usage: Some(Usage {
            calls: 1,
            ..Usage::default()
        }),
        cost: seconds.map(|s| hearing_usd(s, terms)),
        ..Heard::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::fake::{Fake, Reply, TempDir, wav};
    use crate::voice::Reader;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn cfg(base: &str) -> ElevenConfig {
        ElevenConfig {
            base_url: base.to_string(),
            api_key: " ELEVEN-K ".into(),
            voice: "AnnaID".into(),
            ..Default::default()
        }
    }

    fn reading(base: &str, text: &str) -> Reading {
        let cfg = cfg(base);
        Reading {
            key: cfg.key(),
            cfg,
            opts: ElevenOpts::default(),
            text: text.into(),
        }
    }

    fn go(job: &Reading) -> Result<Spoken, JobError> {
        let each = Duration::from_secs(20);
        job.run(each, each * 9, &|| false, &|_, _| {})
    }

    /// Two tenths of a second of samples, with the request's number.
    fn said(n: usize) -> Reply {
        Reply::bytes(200, "audio/pcm", vec![1; 9_600]).with("request-id", &format!("r{n}"))
    }

    fn reads() -> Fake {
        let n = AtomicUsize::new(0);
        Fake::start(move |_| said(n.fetch_add(1, Ordering::SeqCst)))
    }

    fn error(status: u16, code: &str) -> Reply {
        let detail = json!({"type": "x", "code": code, "message": "Told so."});
        Reply::json(status, json!({ "detail": detail }))
    }

    #[test]
    fn the_accounts_voices_are_read_page_by_page() {
        let fake = Fake::start(|r| {
            if r.path.contains("next_page_token=p2") {
                return Reply::json(
                    200,
                    json!({"has_more": false, "voices": [
                        {"voice_id": "KoreanID", "name": " 지민\n", "preview_url": "https://x.example/a.mp3",
                         "labels": {"language": "ko", "gender": "female", "age": "middle_aged"}},
                        {"voice_id": "../no", "name": "A path"}]}),
                );
            }
            Reply::json(
                200,
                json!({"has_more": true, "next_page_token": "p2", "voices": [
                    {"voice_id": "AnnaID", "name": "Anna", "preview_url": "http://x.example/a.mp3", "labels": {"language": "en"}},
                    {"voice_id": "BareID", "name": ""}]}),
            )
        });
        let list = voices(&cfg(&fake.base), "ELEVEN-K", "ko", &|| false).unwrap();
        let ids: Vec<&str> = list.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["KoreanID", "AnnaID", "BareID"]);
        assert_eq!(list[0].name, "지민");
        assert_eq!(list[0].about, "ko · female · middle aged");
        assert_eq!(list[0].sample, "https://x.example/a.mp3");
        assert_eq!(
            (list[1].about.as_str(), list[1].sample.as_str()),
            ("en", "")
        );
        assert_eq!(name_of(&list, "AnnaID"), "Anna");
        assert_eq!(name_of(&list, "BareID"), "BareID");
        assert_eq!(name_of(&list, "GoneID"), "GoneID");
        let asked = fake.requests();
        assert_eq!(
            fake.paths(),
            [
                "GET /v2/voices?page_size=100",
                "GET /v2/voices?page_size=100&next_page_token=p2"
            ]
        );
        assert!(
            asked
                .iter()
                .all(|r| r.header("xi-api-key") == Some("ELEVEN-K"))
        );
        // A server that says "more" for ever is not followed for ever.
        let endless = Fake::start(|_| {
            let some: Vec<Value> = (0..100)
                .map(|i| json!({"voice_id": format!("v{i}")}))
                .collect();
            let next = format!("{}", chrono::Utc::now().timestamp_nanos_opt().unwrap());
            Reply::json(
                200,
                json!({"has_more": true, "next_page_token": next, "voices": some}),
            )
        });
        let list = voices(&cfg(&endless.base), "K", "ko", &|| false).unwrap();
        assert_eq!((list.len(), endless.requests().len()), (MOST_VOICES, 3));
    }

    #[test]
    fn a_long_text_is_read_in_pieces_and_joined() {
        let fake = reads();
        let text = "안녕하세요. ".repeat(1_500);
        let mut job = reading(&fake.base, &text);
        let out = go(&job).unwrap();
        let sent = fake.requests();
        assert!(sent.len() >= 5, "{}", sent.len());
        for (i, r) in sent.iter().enumerate() {
            assert_eq!(r.path, "/v1/text-to-speech/AnnaID?output_format=pcm_24000");
            assert_eq!(r.header("xi-api-key"), Some("ELEVEN-K"));
            let body = r.json();
            assert_eq!(body["model_id"], "eleven_v4");
            assert!(body["text"].as_str().unwrap().chars().count() <= PIECE_CHARS);
            assert!(
                body.get("voice_settings").is_none(),
                "as the voice is set up"
            );
            // The voice goes on where the last request ended.
            let before: Vec<String> = (i.saturating_sub(3)..i).map(|n| format!("r{n}")).collect();
            match before.is_empty() {
                true => assert!(body.get("previous_request_ids").is_none()),
                false => assert_eq!(body["previous_request_ids"], json!(before)),
            }
        }
        let info = speech::wav_info_bytes(&out.wav).unwrap();
        assert_eq!((info.rate, info.channels, info.bits), (24_000, 1, 16));
        assert!((info.seconds() - 0.2 * sent.len() as f64).abs() < 1e-6);
        let chars: usize = sent
            .iter()
            .map(|r| r.json()["text"].as_str().unwrap().chars().count())
            .sum();
        assert_eq!(out.usage.unwrap().calls, sent.len() as u64);
        assert!((out.cost.unwrap() - 0.08 * chars as f64 / 1000.0).abs() < 1e-9);
        // v3 takes no earlier requests.
        job.cfg.model = "eleven_v3".into();
        let fake = reads();
        job.cfg.base_url = fake.base.clone();
        go(&job).unwrap();
        let sent = fake.requests();
        assert!(
            sent.iter()
                .all(|r| r.json().get("previous_request_ids").is_none())
        );
    }

    #[test]
    fn a_voice_is_tuned_within_what_its_model_takes() {
        let fake = reads();
        let mut job = reading(&fake.base, "안녕");
        job.cfg.stability = Some(0.7);
        job.cfg.speed = Some(0.7);
        let mut sent = |model: &str| {
            job.cfg.model = model.into();
            go(&job).unwrap();
            fake.requests().last().unwrap().json()["voice_settings"].clone()
        };
        // Three steps, and no speed.
        assert_eq!(sent("eleven_v4"), json!({"stability": 0.5}));
        assert_eq!(
            sent("eleven_flash_v2_5"),
            json!({"stability": 0.7, "speed": 0.7})
        );
        job.cfg.stability = Some(f32::NAN);
        job.cfg.speed = Some(9.0);
        go(&job).unwrap();
        let body = fake.requests().last().unwrap().json();
        assert_eq!(body["voice_settings"], json!({"speed": 1.2}));
        assert_eq!(usd_per_1000("eleven_flash_v2_5"), Some(0.04));
        assert_eq!(reading_usd("eleven_v9", 1_000), None);
    }

    #[test]
    fn two_people_get_a_voice_each() {
        let text = "민수: 안녕!\n지영: 반가워.\n오늘 어때?\n민수: 좋아.";
        let fake = reads();
        let mut job = reading(&fake.base, text);
        job.opts.second = "BobID".into();
        job.cfg.stability = Some(1.0);
        let out = go(&job).unwrap();
        let sent = fake.requests();
        assert_eq!(
            fake.paths(),
            ["POST /v1/text-to-dialogue?output_format=pcm_24000"]
        );
        assert_eq!(
            sent[0].json(),
            json!({"model_id": "eleven_v4", "settings": {"stability": 1.0}, "inputs": [
                {"voice_id": "AnnaID", "text": "안녕!"},
                {"voice_id": "BobID", "text": "반가워.\n오늘 어때?"},
                {"voice_id": "AnnaID", "text": "좋아."}]})
        );
        // The names are not read, and not paid for.
        let chars = "안녕!반가워.\n오늘 어때?좋아.".chars().count() as f64;
        assert!((out.cost.unwrap() - 0.08 * chars / 1000.0).abs() < 1e-9);
        // A model that reads no talk in one go is sent line by line.
        let fake = reads();
        job.cfg.base_url = fake.base.clone();
        job.cfg.model = "eleven_multilingual_v2".into();
        job.opts.voice = "OwnID".into();
        go(&job).unwrap();
        let voice = |id: &str| format!("POST /v1/text-to-speech/{id}?output_format=pcm_24000");
        assert_eq!(
            fake.paths(),
            [voice("OwnID"), voice("BobID"), voice("OwnID")]
        );
        let sent = fake.requests();
        assert_eq!(sent[1].json()["text"], "반가워.\n오늘 어때?");
        assert!(
            sent.iter()
                .all(|r| r.json().get("previous_request_ids").is_none())
        );
        // No talk of two: nothing is sent.
        job.text = "그냥 글입니다.".into();
        assert!(go(&job).is_err());
        assert_eq!(fake.requests().len(), 3);
    }

    /// Said before anything goes out, or with an address nobody but the person chose.
    #[test]
    fn what_cannot_be_read_is_not_sent() {
        let fake = reads();
        let mut job = reading(&fake.base, "  ");
        assert!(go(&job).is_err(), "no text");
        job.text = "안녕".into();
        job.opts.voice = "../v1/user".into();
        let e = go(&job).unwrap_err();
        assert!(
            e.display(crate::i18n::Lang::Ko).contains("목소리 ID"),
            "{e:?}"
        );
        job.opts.voice.clear();
        job.key = None;
        assert!(matches!(go(&job), Err(JobError::MissingKey)));
        assert!(fake.requests().is_empty());
        let mut plain = cfg("http://api.elevenlabs.example");
        assert!(plain.address().is_err(), "a key in the clear");
        // A test that names no server reaches none.
        plain.base_url = " ".into();
        assert_eq!(plain.address().unwrap(), "http://127.0.0.1:9");
        plain.api_key = " ".into();
        assert_eq!(plain.key(), None);
    }

    /// Nobody picked a voice: the account's first reads.
    #[test]
    fn the_first_voice_reads_when_none_is_picked() {
        let some = Fake::start(|r| match r.method.as_str() {
            "GET" => Reply::json(
                200,
                json!({"voices": [{"voice_id": "FirstID", "name": "F"}]}),
            ),
            _ => said(0),
        });
        let mut job = reading(&some.base, "안녕");
        job.cfg.voice.clear();
        go(&job).unwrap();
        assert_eq!(
            some.paths()[1],
            "POST /v1/text-to-speech/FirstID?output_format=pcm_24000"
        );
        let none = Fake::start(|_| Reply::json(200, json!({"voices": []})));
        job.cfg.base_url = none.base.clone();
        let e = go(&job).unwrap_err();
        assert!(matches!(&e, JobError::Other(m) if m == NO_VOICES), "{e:?}");
    }

    /// A piece that fails after others were read: they stay billed, and the run does not
    /// buy them again.
    #[test]
    fn a_late_failure_keeps_the_bill_and_is_not_retried() {
        let n = AtomicUsize::new(0);
        let fake = Fake::start(move |_| match n.fetch_add(1, Ordering::SeqCst) {
            0 => said(0),
            _ => error(503, "internal_error"),
        });
        let e = go(&reading(&fake.base, &"안녕하세요. ".repeat(900))).unwrap_err();
        assert!(!e.is_retryable(), "{e:?}");
        let first = fake.requests()[0].json()["text"]
            .as_str()
            .unwrap()
            .chars()
            .count();
        match e {
            JobError::SpentPriced(_, used, cost) => {
                assert_eq!(used.calls, 1);
                assert!((cost.unwrap() - 0.08 * first as f64 / 1000.0).abs() < 1e-9);
            }
            other => panic!("{other:?}"),
        }
        // Refused at once, nothing was bought: the run may try again.
        let busy = Fake::start(|_| error(503, "internal_error"));
        assert!(go(&reading(&busy.base, "안녕")).unwrap_err().is_retryable());
        // An answer lost on its way may have been billed.
        let lost = Fake::start(|_| Reply::dropped());
        let e = go(&reading(&lost.base, "안녕")).unwrap_err();
        assert!(!e.is_retryable(), "{e:?}");
        assert_eq!(lost.requests().len(), 1);
    }

    /// Several nodes at once are more than a small plan takes: the refused one waits.
    #[test]
    fn a_busy_account_is_waited_for_and_an_empty_one_is_not() {
        let n = AtomicUsize::new(0);
        let fake = Fake::start(move |_| match n.fetch_add(1, Ordering::SeqCst) {
            0..6 => error(429, "concurrent_limit_exceeded"),
            _ => said(0),
        });
        go(&reading(&fake.base, "안녕")).unwrap();
        assert_eq!(fake.requests().len(), 7);
        let empty = Fake::start(|_| error(429, "quota_exceeded"));
        let e = go(&reading(&empty.base, "안녕")).unwrap_err();
        assert!(e.display(crate::i18n::Lang::Ko).contains("크레딧"), "{e:?}");
        assert_eq!(empty.requests().len(), 1);
    }

    #[test]
    fn a_refusal_says_what_to_do() {
        use crate::i18n::Lang;
        for (status, code, word) in [
            (401, "invalid_api_key", "키를 확인"),
            (402, "insufficient_credits", "크레딧"),
            (403, "insufficient_permissions", "권한"),
            (404, "voice_not_found", "다시 불러와"),
            (403, "subscription_required", "요금제"),
        ] {
            let fake = Fake::start(move |_| error(status, code));
            let e = go(&reading(&fake.base, "안녕")).unwrap_err();
            let shown = e.display(Lang::Ko);
            assert!(
                shown.contains(word) && shown.contains("Told so."),
                "{shown}"
            );
            let english = e.display(Lang::En);
            assert!(
                !english.chars().any(|c| ('가'..='힣').contains(&c)),
                "{english}"
            );
        }
        // Its other shapes: an older one, and a value it does not take.
        let old = json!({"detail": {"status": "missing_permissions", "message": "No."}});
        assert_eq!(
            speech::error_text(&old.to_string()),
            "missing_permissions: No."
        );
        let shape =
            json!({"detail": [{"type": "x", "loc": ["body", "text"], "msg": "Field required"}]});
        assert_eq!(
            speech::error_text(&shape.to_string()),
            "text: Field required"
        );
    }

    #[test]
    fn what_is_no_sound_is_not_saved_as_one() {
        let one = |kind: &'static str, body: &'static [u8]| {
            let fake = Fake::start(move |_| Reply::bytes(200, kind, body.to_vec()));
            go(&reading(&fake.base, "안녕"))
        };
        assert!(one("audio/pcm", b"").is_err());
        assert!(one("text/html", b"<html>a proxy</html>").is_err());
        assert!(one("audio/mpeg", b"ID3").is_err());
        let half = one("application/octet-stream", b"12345").unwrap();
        assert_eq!(speech::wav_info_bytes(&half.wav).unwrap().data_len, 4);
        let whole = Fake::start(|_| Reply::bytes(200, "audio/wav", wav(24_000, 0.5)));
        let out = go(&reading(&whole.base, "안녕")).unwrap();
        assert!((speech::wav_info_bytes(&out.wav).unwrap().seconds() - 0.5).abs() < 1e-6);
    }

    fn ctx<'a>(stop: &'a dyn Fn() -> bool, progress: &'a dyn Fn(String), words: &str) -> Ctx<'a> {
        Ctx {
            deadline: Instant::now() + Duration::from_secs(20),
            stop,
            progress,
            pace: Pace::FAST,
            diarize: true,
            language: "ko-KR".into(),
            keywords: crate::transcribe::keywords_of(words),
            secrets: Vec::new(),
            lang: crate::i18n::Lang::Ko,
        }
    }

    #[test]
    fn a_recording_is_written_down_by_speaker() {
        let dir = TempDir::new("eleven_stt");
        let file = dir.file("회의.wav", &wav(8_000, 2.0));
        let fake = Fake::start(|_| {
            let word = |text: &str, kind: &str, who: Value| json!({"text": text, "type": kind, "speaker_id": who, "end": 1.5});
            Reply::json(
                200,
                json!({"language_code": "kor", "text": "안녕하세요 여러분 네", "words": [
                    word("안녕하세요", "word", "speaker_0".into()),
                    word(" ", "spacing", Value::Null),
                    word("여러분", "word", "speaker_0".into()),
                    word("!", "word", Value::Null),
                    word("(웃음)", "audio_event", "speaker_1".into()),
                    word("네", "word", "speaker_1".into())], "audio_duration_secs": 1800.0}),
            )
        });
        let long = "가".repeat(51);
        let words = format!("가온누리\n[잡음]\n하나 둘 셋 넷 다섯 여섯\n{long}\n김 대표");
        let lines = std::sync::Mutex::new(Vec::new());
        let progress = |line: String| lines.lock().unwrap().push(line);
        let told = ctx(&|| false, &progress, &words);
        let h = transcribe(&told, &cfg(&fake.base), "ELEVEN-K", Path::new(&file)).unwrap();
        assert_eq!(
            crate::transcribe::heard_text(&h, true),
            "화자 1: 안녕하세요 여러분!\n화자 2: 네"
        );
        assert_eq!(
            crate::transcribe::heard_text(&h, false),
            "안녕하세요 여러분 네"
        );
        assert_eq!(h.seconds, Some(1800.0));
        assert!(
            (h.cost.unwrap() - 0.125).abs() < 1e-9,
            "with words to expect"
        );
        assert_eq!(*lines.lock().unwrap(), ["회의.wav · ElevenLabs"]);
        let r = &fake.requests()[0];
        assert_eq!(
            (r.method.as_str(), r.path.as_str()),
            ("POST", "/v1/speech-to-text")
        );
        assert_eq!(r.header("xi-api-key"), Some("ELEVEN-K"));
        for (name, value) in [
            ("model_id", "scribe_v3"),
            ("diarize", "true"),
            ("tag_audio_events", "false"),
            ("language_code", "ko"),
        ] {
            assert_eq!(r.part(name).as_deref(), Some(value), "{name}");
        }
        assert_eq!(r.part_bytes("file").unwrap(), wav(8_000, 2.0));
        // One part each, those the API refuses left out.
        let sent = r.text();
        assert_eq!(sent.matches("name=\"keyterms\"").count(), 2);
        assert!(sent.contains("가온누리") && sent.contains("김 대표") && !sent.contains("잡음"));
    }

    /// Without its own length the answer's is the file's, and a lost answer is not asked for
    /// again: the recording may have been billed.
    #[test]
    fn a_transcript_without_speakers_and_one_that_is_lost() {
        let dir = TempDir::new("eleven_stt2");
        let file = dir.file("a.wav", &wav(8_000, 2.0));
        let fake = Fake::start(|_| Reply::json(200, json!({"text": " 네 ", "words": []})));
        let mut told = ctx(&|| false, &|_| {}, "");
        told.diarize = false;
        told.language = "auto".into();
        let h = transcribe(&told, &cfg(&fake.base), "K", Path::new(&file)).unwrap();
        assert_eq!(crate::transcribe::heard_text(&h, false), "네");
        assert!((h.cost.unwrap() - hearing_usd(2.0, false)).abs() < 1e-12);
        let r = &fake.requests()[0];
        assert_eq!(r.part("diarize").as_deref(), Some("false"));
        assert!(r.part("language_code").is_none() && r.part("keyterms").is_none());
        let lost = Fake::start(|_| Reply::dropped());
        let e = transcribe(&told, &cfg(&lost.base), "K", Path::new(&file)).unwrap_err();
        assert!(!e.is_retryable(), "{e:?}");
        let refused = Fake::start(|_| error(401, "invalid_api_key"));
        let e = transcribe(&told, &cfg(&refused.base), "K", Path::new(&file)).unwrap_err();
        assert!(
            e.display(crate::i18n::Lang::Ko).contains("키를 확인"),
            "{e:?}"
        );
    }

    /// The key is encrypted in the file and out of a document, with the account's voices;
    /// and nothing at all is written while it is not used.
    #[test]
    fn the_key_stays_on_this_pc() {
        let mut speech = speech::SpeechConfig::default();
        let bare = serde_json::to_value(&speech).unwrap();
        assert!(bare.get("eleven").is_none(), "{bare}");
        speech.eleven = cfg("https://api.eu.residency.elevenlabs.io");
        speech.eleven.voices = vec![Voice {
            id: "AnnaID".into(),
            name: "Anna".into(),
            ..Default::default()
        }];
        let saved = serde_json::to_string(&speech).unwrap();
        if cfg!(windows) {
            assert!(!saved.contains("ELEVEN-K"), "{saved}");
        }
        let back: speech::SpeechConfig = serde_json::from_str(&saved).unwrap();
        assert_eq!(back, speech);
        assert_eq!(speech.secrets(), [" ELEVEN-K "]);
        speech.strip_secrets();
        assert_eq!(speech.eleven.api_key, "");
        let given = serde_json::to_string(&speech).unwrap();
        assert!(
            !given.contains("ELEVEN") && !given.contains("Anna\""),
            "{given}"
        );
        assert_eq!(speech.eleven.voice, "AnnaID");
        // A list with an entry of a newer build loses that one.
        let odd = json!({"voices": [{"id": "a", "name": "A"}, {"id": 7}]});
        let read: ElevenConfig = serde_json::from_value(odd).unwrap();
        assert_eq!(read.voices.len(), 1);
        assert_eq!(
            (read.model.as_str(), read.stt_model.as_str()),
            (MODELS[0], HEARING_MODELS[0])
        );
    }

    /// Each engine's own job, or none for a voice that costs nothing.
    #[test]
    fn a_node_gets_the_reader_it_picked() {
        let mut node = crate::node::PromptNode::new(1, "a".into(), "b".into(), true, [0.0; 2]);
        let speech = speech::SpeechConfig {
            eleven: cfg("https://api.elevenlabs.io"),
            ..Default::default()
        };
        let access = crate::picture::MediaAccess::default();
        let mut name = |engine| {
            node.tts_engine = engine;
            let job = Reader::of(&node, &speech, &access, "글");
            job.map(|job| {
                let (each, all) = job.times(Duration::from_secs(60));
                (
                    job.name(),
                    job.model().to_string(),
                    each.as_secs(),
                    all.as_secs(),
                )
            })
        };
        use speech::TtsEngine::{ElevenLabs, Gemini, Gnani, Windows};
        assert_eq!(
            name(ElevenLabs),
            Some(("ElevenLabs", "eleven_v4".to_string(), 300, 600))
        );
        let gemini = name(Gemini).unwrap();
        assert_eq!((gemini.0, gemini.2, gemini.3), ("Gemini", 180, 360));
        assert!(name(Windows).is_none() && name(Gnani).is_none());
    }
}
