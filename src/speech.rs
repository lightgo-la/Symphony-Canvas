//! Shared pieces of the speech services (speech to text, Gnani text to speech): settings,
//! a pacing gate, error bodies, streamed multipart uploads and WAV files.
//!
//! Nothing here is egui. The engines themselves are in `gnani.rs` and `transcribe.rs`.

use crate::run::JobError;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Who turns a recording into text.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum SttEngine {
    /// ReturnZero (Korean first).
    #[default]
    Rtzr,
    /// Naver CLOVA Speech (long-sentence API).
    Clova,
    #[serde(rename = "openai")]
    OpenAi,
    Gemini,
    ElevenLabs,
    /// Gnani.ai (Indian languages and en-IN only; no Korean).
    Gnani,
}

impl SttEngine {
    pub const ALL: [SttEngine; 6] = [
        SttEngine::Rtzr,
        SttEngine::Clova,
        SttEngine::OpenAi,
        SttEngine::Gemini,
        SttEngine::ElevenLabs,
        SttEngine::Gnani,
    ];

    /// Product names stay as they are in either language.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Rtzr => "RTZR (ReturnZero)",
            Self::Clova => "Naver CLOVA Speech",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::ElevenLabs => "ElevenLabs",
            Self::Gnani => "Gnani.ai",
        }
    }

    /// Whether it reads Korean speech.
    pub fn korean(&self) -> bool {
        !matches!(self, Self::Gnani)
    }
}

/// Who reads an audio node's text out.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TtsEngine {
    /// The voices installed in Windows (nothing leaves the PC).
    #[default]
    Windows,
    Gnani,
    Gemini,
    ElevenLabs,
}

impl TtsEngine {
    pub const ALL: [TtsEngine; 4] = [
        TtsEngine::Windows,
        TtsEngine::Gemini,
        TtsEngine::ElevenLabs,
        TtsEngine::Gnani,
    ];

    pub fn is_default(&self) -> bool {
        *self == TtsEngine::Windows
    }

    /// Product names stay as they are in either language.
    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        match self {
            Self::Windows => crate::i18n::t(lang, "Windows 음성"),
            Self::Gemini => "Google Gemini",
            Self::ElevenLabs => "ElevenLabs",
            Self::Gnani => "Gnani.ai",
        }
    }
}

pub const GNANI_BASE: &str = "https://api.vachana.ai";
pub const RTZR_BASE: &str = "https://openapi.vito.ai";

/// Gnani text-to-speech and speech-to-text choices.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GnaniSpeech {
    #[serde(default = "gnani_base")]
    pub base_url: String,
    #[serde(default = "tts_model")]
    pub tts_model: String,
    #[serde(default = "tts_voice")]
    pub tts_voice: String,
    #[serde(default = "auto")]
    pub tts_language: String,
    #[serde(default = "one")]
    pub tts_speed: f32,
    #[serde(default = "stt_model")]
    pub stt_model: String,
    #[serde(default = "en_in")]
    pub stt_language: String,
    #[serde(default = "stt_format")]
    pub stt_format: String,
    /// Speakers a batch job splits the talk into when telling speakers apart (1-8).
    #[serde(default = "five")]
    pub speakers: u32,
}

impl Default for GnaniSpeech {
    fn default() -> Self {
        Self {
            base_url: gnani_base(),
            tts_model: tts_model(),
            tts_voice: tts_voice(),
            tts_language: auto(),
            tts_speed: 1.0,
            stt_model: stt_model(),
            stt_language: en_in(),
            stt_format: stt_format(),
            speakers: 5,
        }
    }
}

/// RTZR credentials and choices. The credentials are encrypted in the settings file and never
/// written to a shared or saved document.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RtzrConfig {
    #[serde(default = "rtzr_base")]
    pub base_url: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub client_id: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub client_secret: String,
    /// `sommers` (Korean) or `whisper`.
    #[serde(default = "sommers")]
    pub model: String,
    /// `GENERAL` or `CALL`.
    #[serde(default = "general")]
    pub domain: String,
}

impl Default for RtzrConfig {
    fn default() -> Self {
        Self {
            base_url: rtzr_base(),
            client_id: String::new(),
            client_secret: String::new(),
            model: sommers(),
            domain: general(),
        }
    }
}

/// CLOVA Speech: the domain's Invoke URL names the account's own domain, so it is kept like
/// a token (encrypted, never shared), next to the secret key.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ClovaConfig {
    #[serde(default, with = "crate::secret::serde_secret")]
    pub invoke_url: String,
    #[serde(default, with = "crate::secret::serde_secret")]
    pub secret_key: String,
    /// `ko-KR`, `en-US`, `enko`, `ja`, `zh-cn`, `zh-tw`.
    #[serde(default = "ko_kr")]
    pub language: String,
}

impl Default for ClovaConfig {
    fn default() -> Self {
        Self {
            invoke_url: String::new(),
            secret_key: String::new(),
            language: ko_kr(),
        }
    }
}

/// The speech settings of this PC (never taken from an opened document).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SpeechConfig {
    /// Engine of a speech-to-text node that has none of its own.
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub stt_engine: SttEngine,
    /// Spoken language (ISO 639-1, e.g. `ko`) for OpenAI, Gemini and RTZR whisper.
    #[serde(default = "ko")]
    pub stt_language: String,
    /// Tells the speakers apart (`화자 1: …` lines).
    #[serde(default)]
    pub stt_diarize: bool,
    #[serde(default = "openai_stt_model")]
    pub openai_model: String,
    /// Gemini model for transcripts; empty uses `transcribe::GEMINI_TRANSCRIBE`.
    #[serde(default)]
    pub gemini_model: String,
    /// Gemini's voices (audio nodes).
    #[serde(default)]
    pub gemini_voice: crate::voice::GeminiVoice,
    #[serde(default)]
    pub gnani: GnaniSpeech,
    #[serde(default)]
    pub rtzr: RtzrConfig,
    #[serde(default)]
    pub clova: ClovaConfig,
    /// Left out of the file until it is used: what a run's record is compared by holds these
    /// settings, and an older record knows nothing of it.
    #[serde(
        default,
        skip_serializing_if = "crate::eleven::ElevenConfig::is_default"
    )]
    pub eleven: crate::eleven::ElevenConfig,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        Self {
            stt_engine: SttEngine::default(),
            stt_language: ko(),
            stt_diarize: false,
            openai_model: openai_stt_model(),
            gemini_model: String::new(),
            gemini_voice: Default::default(),
            gnani: GnaniSpeech::default(),
            rtzr: RtzrConfig::default(),
            clova: ClovaConfig::default(),
            eleven: Default::default(),
        }
    }
}

impl SpeechConfig {
    /// Clears what unlocks an account or names one (export, sharing, "save as").
    pub fn strip_secrets(&mut self) {
        self.rtzr.client_id.clear();
        self.rtzr.client_secret.clear();
        self.clova.invoke_url.clear();
        self.clova.secret_key.clear();
        self.eleven.api_key.clear();
        self.eleven.voices.clear();
    }

    /// Every secret value, for scrubbing error texts.
    pub fn secrets(&self) -> Vec<String> {
        [
            &self.rtzr.client_id,
            &self.rtzr.client_secret,
            &self.clova.invoke_url,
            &self.clova.secret_key,
            &self.eleven.api_key,
        ]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .collect()
    }
}

fn gnani_base() -> String {
    GNANI_BASE.to_string()
}
fn rtzr_base() -> String {
    RTZR_BASE.to_string()
}
fn tts_model() -> String {
    "timbre-v3.0".to_string()
}
fn tts_voice() -> String {
    "Avinash".to_string()
}
fn auto() -> String {
    "auto".to_string()
}
fn one() -> f32 {
    1.0
}
fn stt_model() -> String {
    "prisma-v3.0".to_string()
}
fn en_in() -> String {
    "en-IN".to_string()
}
fn stt_format() -> String {
    "transcribe".to_string()
}
fn five() -> u32 {
    5
}
fn sommers() -> String {
    "sommers".to_string()
}
fn general() -> String {
    "GENERAL".to_string()
}
fn ko() -> String {
    "ko".to_string()
}
fn ko_kr() -> String {
    "ko-KR".to_string()
}
fn openai_stt_model() -> String {
    "gpt-transcribe".to_string()
}

// ── Gnani catalog (docs.gnani.ai, 2026-12-12) ──────────────────────

pub const GNANI_TTS_MODELS: [&str; 2] = ["timbre-v3.0", "timbre-v2.5"];
pub const GNANI_TTS_LANGUAGES: [&str; 12] = [
    "auto", "hi-IN", "en-IN", "hi-en", "ta-IN", "te-IN", "kn-IN", "ml-IN", "mr-IN", "pa-IN",
    "bn-IN", "gu-IN",
];
pub const GNANI_V3_VOICES: [&str; 34] = [
    "Avinash",
    "Shivani",
    "Lakshmi",
    "Kalpana",
    "Shubham",
    "Prakash",
    "Devansh",
    "Yashraj",
    "Chetana",
    "Vasudha",
    "Harshad",
    "Riyaa",
    "Tarika",
    "Anitasingh",
    "Lakshmidevi",
    "Priyasharm",
    "Rahulmehta",
    "Vikramdasu",
    "Sohini",
    "Arko",
    "Sunaina",
    "Rajeev",
    "Rajni",
    "Mahendra",
    "Neelam",
    "Rakesh",
    "Shruthi",
    "Manjunath",
    "Rekha",
    "Vinod",
    "Santosh",
    "Sneha",
    "Nitin",
    "Swathi",
];
/// timbre-v2.5 voices with the language each is recommended for.
pub const GNANI_V25_VOICES: [(&str, &str); 42] = [
    ("Kaveri", "en-IN"),
    ("Trupti", "en-IN"),
    ("Devika", "en-IN"),
    ("Pranav", "en-IN"),
    ("Shlok", "en-IN"),
    ("Girish", "en-IN"),
    ("Nalini", "hi-IN"),
    ("Bhavna", "hi-IN"),
    ("Yashvi", "hi-IN"),
    ("Urmila", "hi-IN"),
    ("Jwala", "hi-IN"),
    ("Chitra", "hi-IN"),
    ("Ambuja", "hi-IN"),
    ("Deepak", "hi-IN"),
    ("Roopesh", "hi-IN"),
    ("Vikrant", "hi-IN"),
    ("Hemraj", "hi-IN"),
    ("Jalaj", "hi-IN"),
    ("Omkar", "hi-IN"),
    ("Poorvi", "hi-en"),
    ("Asmita", "ta-IN"),
    ("Trisha", "ta-IN"),
    ("Brinda", "ta-IN"),
    ("Vedika", "ta-IN"),
    ("Noopur", "ta-IN"),
    ("Suhana", "te-IN"),
    ("Lehara", "te-IN"),
    ("Lavanya", "te-IN"),
    ("Yukti", "te-IN"),
    ("Varuni", "te-IN"),
    ("Saanvi", "kn-IN"),
    ("Kavin", "kn-IN"),
    ("Reshma", "ml-IN"),
    ("Riyaan", "ml-IN"),
    ("Zahira", "mr-IN"),
    ("Ishaan", "mr-IN"),
    ("Kirra", "bn-IN"),
    ("Dhruva", "bn-IN"),
    ("Falak", "gu-IN"),
    ("Veera", "gu-IN"),
    ("Mehuli", "pa-IN"),
    ("Zayan", "pa-IN"),
];
pub const GNANI_STT_MODELS: [&str; 2] = ["prisma-v3.0", "prisma-v2.5"];
pub const GNANI_STT_LANGUAGES: [&str; 11] = [
    "en-IN",
    "hi-IN",
    "bn-IN",
    "gu-IN",
    "kn-IN",
    "ml-IN",
    "mr-IN",
    "pa-IN",
    "ta-IN",
    "te-IN",
    "indic-auto",
];
pub const GNANI_STT_FORMATS: [&str; 4] = ["transcribe", "verbatim", "codemix", "transliterate"];

/// The voices `model` has (case-sensitive names as the API wants them).
pub fn gnani_voices(model: &str) -> Vec<&'static str> {
    if model == "timbre-v2.5" {
        GNANI_V25_VOICES.iter().map(|(v, _)| *v).collect()
    } else {
        GNANI_V3_VOICES.to_vec()
    }
}

impl GnaniSpeech {
    /// Puts every choice back inside what the API takes (a voice of another model, a speed
    /// the model does not offer, a language this version never listed).
    pub fn sanitize(&mut self) {
        if !GNANI_TTS_MODELS.contains(&self.tts_model.as_str()) {
            self.tts_model = tts_model();
        }
        let voices = gnani_voices(&self.tts_model);
        if !voices.contains(&self.tts_voice.as_str()) {
            self.tts_voice = voices[0].to_string();
        }
        if !GNANI_TTS_LANGUAGES.contains(&self.tts_language.as_str()) {
            self.tts_language = auto();
        }
        self.tts_speed = tts_speed_for(&self.tts_model, self.tts_speed);
        if !GNANI_STT_MODELS.contains(&self.stt_model.as_str()) {
            self.stt_model = stt_model();
        }
        let multi_ok = self.stt_model == "prisma-v3.0";
        let codes: Vec<&str> = self.stt_language.split(',').map(str::trim).collect();
        let valid = !codes.is_empty()
            && codes.len() <= if multi_ok { 4 } else { 1 }
            && codes
                .iter()
                .all(|c| GNANI_STT_LANGUAGES.contains(c) && (multi_ok || *c != "indic-auto"))
            && (codes.len() == 1 || !codes.contains(&"indic-auto"));
        if !valid {
            self.stt_language = en_in();
        }
        if !GNANI_STT_FORMATS.contains(&self.stt_format.as_str()) {
            self.stt_format = stt_format();
        }
        self.speakers = self.speakers.clamp(1, 8);
    }
}

/// A speed `model` takes: timbre-v3.0 has 0.8, 1.0 and 1.2 only (the nearest is taken);
/// timbre-v2.5 anything from 0.85 to 1.15.
pub fn tts_speed_for(model: &str, speed: f32) -> f32 {
    let speed = if speed.is_finite() { speed } else { 1.0 };
    if model == "timbre-v2.5" {
        (speed.clamp(0.85, 1.15) * 100.0).round() / 100.0
    } else {
        *[0.8_f32, 1.0, 1.2]
            .iter()
            .min_by(|a, b| {
                (*a - speed)
                    .abs()
                    .partial_cmp(&(*b - speed).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(&1.0)
    }
}

// ── Pacing ─────────────────────────────────────────────────────────

/// Why a wait ended without its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    Timeout,
}

impl From<Stop> for JobError {
    fn from(s: Stop) -> Self {
        match s {
            Stop::Cancelled => JobError::Cancelled,
            Stop::Timeout => JobError::Timeout,
        }
    }
}

/// One request at a time, each starting at least `spacing` after the last one ended. The
/// Gnani plans allow one request a second and one at once per key, for the language model,
/// speech and transcripts together; a second request at once is refused with 429.
pub struct Gate {
    state: Mutex<(bool, Option<Instant>)>,
    turn: Condvar,
    spacing: Duration,
}

/// The holder's turn; dropping it lets the next request go.
pub struct Permit<'a> {
    gate: &'a Gate,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap_or_else(|p| p.into_inner());
        *state = (false, Some(Instant::now()));
        self.gate.turn.notify_all();
    }
}

impl Gate {
    pub const fn new(spacing: Duration) -> Self {
        Self {
            state: Mutex::new((false, None)),
            turn: Condvar::new(),
            spacing,
        }
    }

    /// Waits for the turn: until no request runs and `spacing` has passed since the last.
    /// `stop` is asked every few milliseconds (a cancel), `deadline` ends the wait.
    pub fn enter(
        &self,
        deadline: Instant,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Permit<'_>, Stop> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if stop() {
                return Err(Stop::Cancelled);
            }
            let now = Instant::now();
            let ready = state.1.map_or(now, |last| last + self.spacing);
            if !state.0 && now >= ready {
                *state = (true, Some(now));
                return Ok(Permit { gate: self });
            }
            if now >= deadline {
                return Err(Stop::Timeout);
            }
            let wait = if state.0 {
                Duration::from_millis(50)
            } else {
                (ready - now).min(Duration::from_millis(50))
            };
            state = self
                .turn
                .wait_timeout(state, wait.min(deadline - now))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

/// Spacing between Gnani requests: a little over the plan's one per second.
pub const GNANI_SPACING: Duration = Duration::from_millis(1050);

/// The gate every Gnani call of this app goes through (language model, speech, transcripts).
pub fn gnani_gate() -> &'static Gate {
    static GATE: Gate = Gate::new(if cfg!(test) {
        Duration::from_millis(20)
    } else {
        GNANI_SPACING
    });
    &GATE
}

/// How long the waits between tries and status checks are. Tests use short ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Wait after a 429 without `Retry-After`.
    pub retry_wait: Duration,
    /// Tries after the first one for a 429.
    pub max_retries: u32,
    /// Longest `Retry-After` waited for; a longer one ends the try.
    pub retry_cap: Duration,
    /// Between status checks of a Gnani batch job (10 s), RTZR and CLOVA jobs (5 s) and a
    /// Gemini file still being processed.
    pub poll_gnani: Duration,
    pub poll_rtzr: Duration,
    pub poll_clova: Duration,
    pub poll_gemini: Duration,
    /// Failures that may pass (a 5xx, the network, a reply that is not JSON) in a row a
    /// status check of an accepted job waits out before it gives up (see `poll`).
    pub poll_failures: u32,
    /// The longest of the growing waits between those tries.
    pub backoff_cap: Duration,
}

impl Pace {
    pub const LIVE: Pace = Pace {
        retry_wait: Duration::from_secs(2),
        max_retries: 3,
        retry_cap: Duration::from_secs(60),
        poll_gnani: Duration::from_secs(10),
        poll_rtzr: Duration::from_secs(5),
        poll_clova: Duration::from_secs(5),
        poll_gemini: Duration::from_secs(2),
        // 2, 4, 8 … 60 s: about six minutes of an unreachable service.
        poll_failures: 10,
        backoff_cap: Duration::from_secs(60),
    };

    #[cfg(test)]
    pub const FAST: Pace = Pace {
        retry_wait: Duration::from_millis(40),
        max_retries: 3,
        retry_cap: Duration::from_secs(2),
        poll_gnani: Duration::from_millis(30),
        poll_rtzr: Duration::from_millis(30),
        poll_clova: Duration::from_millis(30),
        poll_gemini: Duration::from_millis(30),
        poll_failures: 4,
        backoff_cap: Duration::from_millis(200),
    };

    /// The wait before the `n`th try in a row (1 = the first): doubling from `retry_wait`
    /// up to `backoff_cap`.
    pub fn backoff(&self, n: u32) -> Duration {
        let factor = 1u32 << n.saturating_sub(1).min(16);
        self.retry_wait.saturating_mul(factor).min(self.backoff_cap)
    }

    /// What the app runs with.
    pub fn for_app() -> Pace {
        #[cfg(test)]
        {
            Pace::FAST
        }
        #[cfg(not(test))]
        {
            Pace::LIVE
        }
    }
}

/// Sleeps `wait` in short steps; Err when `stop` says so or the deadline comes first.
pub fn pause(wait: Duration, deadline: Instant, stop: &dyn Fn() -> bool) -> Result<(), Stop> {
    let until = Instant::now() + wait;
    loop {
        if stop() {
            return Err(Stop::Cancelled);
        }
        let now = Instant::now();
        if now >= until {
            return Ok(());
        }
        if now >= deadline {
            return Err(Stop::Timeout);
        }
        std::thread::sleep(
            (until - now)
                .min(deadline - now)
                .min(Duration::from_millis(25)),
        );
    }
}

// ── Errors ─────────────────────────────────────────────────────────

/// The readable part of an error body, in any of the shapes the speech services send:
/// `{"error":{message,code,type}}`, `{"error":"…","code","message"}`,
/// `{"detail":{error_code|code|status,message}}`, `{"detail":"…"}`,
/// `{"detail":[{"loc":[…,"field"],"msg"}]}` (a value it does not take),
/// `{"success":false,"message"}`, `{"code","msg"}` (RTZR), `{"result":"ERROR_…","message"}`
/// (CLOVA). Else the body, cut.
pub fn error_text(body: &str) -> String {
    let s = |v: &serde_json::Value| -> Option<String> {
        match v {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let join = |code: Option<String>, msg: Option<String>| match (code, msg) {
        (Some(c), Some(m)) if !m.contains(&c) => Some(format!("{c}: {m}")),
        (_, Some(m)) => Some(m),
        (Some(c), None) => Some(c),
        (None, None) => None,
    };
    let found = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            let err = &v["error"];
            if err.is_object() {
                return join(
                    s(&err["code"]).or_else(|| s(&err["type"])),
                    s(&err["message"]),
                );
            }
            if let Some(e) = s(err) {
                return join(s(&v["code"]), s(&v["message"]).or(Some(e)));
            }
            let detail = &v["detail"];
            if detail.is_object() {
                return join(
                    s(&detail["error_code"])
                        .or_else(|| s(&detail["code"]))
                        .or_else(|| s(&detail["status"])),
                    s(&detail["message"]),
                );
            }
            if let Some(first) = detail.as_array().and_then(|all| all.first()) {
                let field = first["loc"].as_array().and_then(|loc| loc.last());
                return join(field.and_then(s), s(&first["msg"]));
            }
            if let Some(d) = s(detail) {
                return Some(d);
            }
            if let Some(r) = s(&v["result"]).filter(|r| r.starts_with("ERROR") || r == "FAILED") {
                return join(Some(r), s(&v["message"]));
            }
            join(s(&v["code"]), s(&v["msg"]).or_else(|| s(&v["message"])))
        });
    crate::llm::trim_error(&found.unwrap_or_else(|| body.to_string()))
}

/// `text` with each secret replaced: a server that echoes a key, or an error that carries
/// an address, must not put it into an output, a run record or a trace.
pub fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= 4) {
        out = out.replace(s, "***");
    }
    out
}

/// The readable line of an error body with the secrets out. Scrubbed before it is cut:
/// cut first, a secret across the cut left its first part behind.
pub fn error_line(body: &str, secrets: &[String]) -> String {
    scrub(&error_text(&scrub(body, secrets)), secrets)
}

/// A failed send: a time-out, or the network (without the address, which can carry a
/// presigned signature).
pub fn send_failed(e: reqwest::Error, secrets: &[String]) -> JobError {
    if e.is_timeout() {
        JobError::Timeout
    } else {
        JobError::Network(scrub(&crate::http::why(&e), secrets))
    }
}

/// A response that holds the gate's turn (when there is a gate) until it is dropped, so
/// a body read later still counts as the one request at a time.
pub struct Held<'a> {
    pub resp: reqwest::blocking::Response,
    pub turn: Option<Permit<'a>>,
}

/// What a try needs besides the request itself.
pub struct Try<'g, 'a> {
    pub gate: Option<&'g Gate>,
    pub pace: Pace,
    pub deadline: Instant,
    /// True once the caller gave up (a cancel).
    pub stop: &'a dyn Fn() -> bool,
    pub secrets: &'a [String],
    /// Error codes of a 429 that waiting does not fix (a daily or monthly quota).
    pub final_codes: &'a [&'a str],
}

/// Sends what `build` makes (built again for every try: an upload body is read once).
/// A 429 waits for `Retry-After` (or `pace.retry_wait`) and tries again, at most
/// `pace.max_retries` times. So do a server that turned it away unread (503, 529) and one that
/// was not reached at all: over one of those, the pieces read before it (paid) or the
/// recording just uploaded were thrown away. Any other error status is an error with the
/// body's message.
pub fn send<'g>(
    t: &Try<'g, '_>,
    build: &mut dyn FnMut() -> Result<reqwest::blocking::RequestBuilder, JobError>,
) -> Result<Held<'g>, JobError> {
    send_or(t, build, &|e| send_failed(e, t.secrets))
}

/// `send`, with `failed` saying what a request that got no answer ends as.
pub fn send_or<'g>(
    t: &Try<'g, '_>,
    build: &mut dyn FnMut() -> Result<reqwest::blocking::RequestBuilder, JobError>,
    failed: &dyn Fn(reqwest::Error) -> JobError,
) -> Result<Held<'g>, JobError> {
    let mut tries = 0;
    loop {
        if (t.stop)() {
            return Err(JobError::Cancelled);
        }
        if Instant::now() >= t.deadline {
            return Err(JobError::Timeout);
        }
        let turn = match t.gate {
            Some(g) => Some(g.enter(t.deadline, &mut || (t.stop)())?),
            None => None,
        };
        let request = build()?;
        let sent = stoppable(t.stop, || request.send());
        let resp = match sent {
            Ok(resp) => resp,
            Err(_) if (t.stop)() => return Err(JobError::Cancelled),
            Err(e) => {
                let wait = t.pace.backoff(tries + 1);
                let again = e.is_connect()
                    && tries < t.pace.max_retries.min(CONNECT_RETRIES)
                    && Instant::now() + wait < t.deadline;
                let e = failed(e);
                if !again {
                    return Err(e);
                }
                drop(turn);
                tries += 1;
                pause(wait, t.deadline, t.stop)?;
                continue;
            }
        };
        let status = resp.status().as_u16();
        if resp.status().is_success() {
            return Ok(Held { resp, turn });
        }
        let wait = crate::llm::retry_after(resp.headers()).map(Duration::from_secs);
        let body = resp.text().unwrap_or_default();
        drop(turn);
        let msg = error_line(&body, t.secrets);
        if matches!(status, 503 | 529) {
            let wait = wait.unwrap_or_else(|| t.pace.backoff(tries + 1));
            if tries >= t.pace.max_retries
                || wait > t.pace.retry_cap
                || Instant::now() + wait >= t.deadline
            {
                return Err(JobError::ApiStatus(status, msg));
            }
            tries += 1;
            pause(wait, t.deadline, t.stop)?;
            continue;
        }
        if status != 429 {
            return Err(JobError::ApiStatus(status, msg));
        }
        let last = t.final_codes.iter().any(|c| body.contains(c));
        let wait = wait.unwrap_or(t.pace.retry_wait);
        if last || tries >= t.pace.max_retries || wait > t.pace.retry_cap {
            return Err(if last {
                JobError::ApiStatus(429, msg)
            } else {
                JobError::Throttled(429, msg, wait.as_secs().max(1))
            });
        }
        tries += 1;
        pause(wait, t.deadline, t.stop)?;
    }
}

/// Tries a request that never reached the service gets on top of its first.
const CONNECT_RETRIES: u32 = 2;

thread_local! {
    /// What says that the upload this thread is sending is not wanted any more.
    static STOP: std::cell::Cell<Option<&'static dyn Fn() -> bool>> =
        const { std::cell::Cell::new(None) };
}

/// Runs `send` with `stop` asked before each piece of an upload's body is read. A cancelled
/// upload went on to its last byte: a recording of hours, over a slow line.
fn stoppable<T>(stop: &dyn Fn() -> bool, send: impl FnOnce() -> T) -> T {
    struct Back(Option<&'static dyn Fn() -> bool>);
    impl Drop for Back {
        fn drop(&mut self) {
            STOP.set(self.0);
        }
    }
    // SAFETY: only `Watched::read` on this thread calls it, while `send` runs: `Back` takes it
    // out again before `stop` can go away, on a panic too.
    let stop = unsafe { std::mem::transmute::<&dyn Fn() -> bool, &'static dyn Fn() -> bool>(stop) };
    let _back = Back(STOP.replace(Some(stop)));
    send()
}

/// An upload's body: reading it ends as soon as the upload is stopped. reqwest's blocking
/// client reads it on the thread that sends.
struct Watched<R>(R);

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if STOP.get().is_some_and(|stop| stop()) {
            return Err(std::io::Error::other("stopped"));
        }
        self.0.read(buf)
    }
}

/// The JSON of a successful response.
pub fn json_of(held: Held<'_>, secrets: &[String]) -> Result<serde_json::Value, JobError> {
    let body = held.resp.bytes().map_err(|e| send_failed(e, secrets))?;
    serde_json::from_slice(&body).map_err(|e| JobError::Parse(scrub(&e.to_string(), secrets)))
}

/// What one status check came back with.
enum Checked {
    Json(serde_json::Value),
    /// A 429 that waiting fixes, with the wait it asked for.
    Busy(Option<Duration>),
    Failed(JobError),
}

/// A failure a status check waits out: the network, the one request's time-out, a 408 or
/// 5xx, or a 200 whose body is not JSON (a gateway's page).
fn passing(e: &JobError) -> bool {
    matches!(
        e,
        JobError::Network(_)
            | JobError::Timeout
            | JobError::Parse(_)
            | JobError::ApiStatus(408 | 500..=599, _)
    )
}

/// Asks a service about a job it has accepted, and bills, or fetches what the job made
/// (GET only: asking twice is harmless). Unlike `send`, a failure that may pass never ends
/// the job: a 429 waits for its `Retry-After` (however long) or a growing wait and asks
/// again, until the deadline or a cancel; a failure of `passing` asks again after a growing
/// wait, up to `pace.poll_failures` of them in a row. A quota 429, a refused key or a job
/// the service does not know ends it, as `send` would. Ended by a 429 or a time-out here,
/// a node used to be run again, which uploaded every recording (and paid) once more.
pub fn poll(
    t: &Try<'_, '_>,
    build: &mut dyn FnMut() -> Result<reqwest::blocking::RequestBuilder, JobError>,
) -> Result<serde_json::Value, JobError> {
    let (mut failures, mut busy) = (0u32, 0u32);
    loop {
        if (t.stop)() {
            return Err(JobError::Cancelled);
        }
        if Instant::now() >= t.deadline {
            return Err(JobError::Timeout);
        }
        let turn = match t.gate {
            Some(g) => Some(g.enter(t.deadline, &mut || (t.stop)())?),
            None => None,
        };
        let checked = match build()?.send() {
            Err(e) => Checked::Failed(send_failed(e, t.secrets)),
            Ok(resp) if resp.status().is_success() => match resp.text() {
                Err(e) => Checked::Failed(send_failed(e, t.secrets)),
                Ok(body) => match serde_json::from_str(&body) {
                    Ok(v) => Checked::Json(v),
                    Err(e) => Checked::Failed(JobError::Parse(scrub(&e.to_string(), t.secrets))),
                },
            },
            Ok(resp) => {
                let status = resp.status().as_u16();
                let wait = crate::llm::retry_after(resp.headers()).map(Duration::from_secs);
                let body = resp.text().unwrap_or_default();
                if status == 429 && !t.final_codes.iter().any(|c| body.contains(c)) {
                    Checked::Busy(wait)
                } else {
                    Checked::Failed(JobError::ApiStatus(status, error_line(&body, t.secrets)))
                }
            }
        };
        drop(turn);
        let wait = match checked {
            Checked::Json(v) => return Ok(v),
            Checked::Busy(wait) => {
                busy += 1;
                wait.unwrap_or_else(|| t.pace.backoff(busy))
            }
            Checked::Failed(e) if passing(&e) && failures < t.pace.poll_failures => {
                failures += 1;
                t.pace.backoff(failures)
            }
            Checked::Failed(e) => return Err(e),
        };
        pause(wait, t.deadline, t.stop)?;
    }
}

/// A failure after a service took a recording (and bills for it): the job's number goes
/// along, so the result can still be found with the service, and the failure is not one a
/// retry would answer by uploading the recording anew. A cancel stays a cancel.
pub fn after_accept(e: JobError, name: &str, engine: &str, job: &str) -> JobError {
    match e {
        JobError::Cancelled => JobError::Cancelled,
        e => {
            let e = e.display(crate::i18n::Lang::Ko);
            JobError::Other(format!(
                "{name}: {engine} 작업 {job}의 결과를 받지 못했습니다 — {e}"
            ))
        }
    }
}

// ── Multipart (streamed) ───────────────────────────────────────────

enum Part {
    Bytes(Vec<u8>),
    File(std::path::PathBuf, u64, u64),
}

/// A `multipart/form-data` body whose file parts are read from disk while it is sent, so a
/// recording of gigabytes is never held in memory.
pub struct Multipart {
    boundary: String,
    parts: Vec<Part>,
}

impl Default for Multipart {
    fn default() -> Self {
        Self::new()
    }
}

/// A part name or file name safe inside a quoted header value.
fn header_safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '"' | '\r' | '\n' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

impl Multipart {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self {
            boundary: format!("----SymphonyCanvas{seed:x}"),
            parts: Vec::new(),
        }
    }

    fn head(&mut self, name: &str, file: Option<&str>, mime: Option<&str>) {
        let mut h = format!(
            "--{}\r\nContent-Disposition: form-data; name=\"{}\"",
            self.boundary,
            header_safe(name)
        );
        if let Some(f) = file {
            h.push_str(&format!("; filename=\"{}\"", header_safe(f)));
        }
        h.push_str("\r\n");
        if let Some(m) = mime {
            h.push_str(&format!("Content-Type: {m}\r\n"));
        }
        h.push_str("\r\n");
        self.parts.push(Part::Bytes(h.into_bytes()));
    }

    pub fn text(mut self, name: &str, value: &str) -> Self {
        self.head(name, None, None);
        self.parts
            .push(Part::Bytes(format!("{value}\r\n").into_bytes()));
        self
    }

    /// A text part declared as JSON (`Content-Type: application/json`).
    pub fn json(mut self, name: &str, value: &serde_json::Value) -> Self {
        self.head(name, None, Some("application/json"));
        self.parts
            .push(Part::Bytes(format!("{value}\r\n").into_bytes()));
        self
    }

    /// `len` bytes of `path` from `offset`, read while sending.
    pub fn file(mut self, name: &str, path: &Path, mime: &str, offset: u64, len: u64) -> Self {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "audio".to_string());
        self.head(name, Some(&file_name), Some(mime));
        self.parts.push(Part::File(path.to_path_buf(), offset, len));
        self.parts.push(Part::Bytes(b"\r\n".to_vec()));
        self
    }

    /// A WAV of its own made of `len` sample bytes of the WAV at `path` from `offset`,
    /// after the header `info` gives them; read while sending (a 4 GB recording in 24 MB
    /// pieces was read into memory whole before the first piece went).
    pub fn wav_piece(
        mut self,
        name: &str,
        file_name: &str,
        info: &WavInfo,
        path: &Path,
        offset: u64,
        len: u64,
    ) -> Self {
        self.head(name, Some(file_name), Some("audio/wav"));
        self.parts.push(Part::Bytes(wav_header(info, len)));
        self.parts.push(Part::File(path.to_path_buf(), offset, len));
        self.parts.push(Part::Bytes(b"\r\n".to_vec()));
        self
    }

    /// (content type, body of known length).
    pub fn body(self) -> Result<(String, reqwest::blocking::Body), JobError> {
        let mut len = 0u64;
        let mut reader: Box<dyn Read + Send> = Box::new(std::io::empty());
        for part in self.parts {
            match part {
                Part::Bytes(b) => {
                    len += b.len() as u64;
                    reader = Box::new(reader.chain(std::io::Cursor::new(b)));
                }
                Part::File(path, offset, n) => {
                    let mut f = std::fs::File::open(&path).map_err(|e| {
                        JobError::Other(format!(
                            "{}: 파일을 읽지 못했습니다 ({e})",
                            file_label(&path)
                        ))
                    })?;
                    f.seek(SeekFrom::Start(offset))
                        .map_err(|e| JobError::Other(e.to_string()))?;
                    len += n;
                    reader = Box::new(reader.chain(f.take(n)));
                }
            }
        }
        let close = format!("--{}--\r\n", self.boundary).into_bytes();
        len += close.len() as u64;
        reader = Box::new(reader.chain(std::io::Cursor::new(close)));
        Ok((
            format!("multipart/form-data; boundary={}", self.boundary),
            reqwest::blocking::Body::sized(Watched(reader), len),
        ))
    }
}

/// A file's bytes from `offset`, streamed with a known length (a presigned PUT).
pub fn file_body(path: &Path, offset: u64, len: u64) -> Result<reqwest::blocking::Body, JobError> {
    let mut f = std::fs::File::open(path).map_err(|e| {
        JobError::Other(format!(
            "{}: 파일을 읽지 못했습니다 ({e})",
            file_label(path)
        ))
    })?;
    f.seek(SeekFrom::Start(offset))
        .map_err(|e| JobError::Other(e.to_string()))?;
    Ok(reqwest::blocking::Body::sized(Watched(f.take(len)), len))
}

pub fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// A time limit for sending `bytes`: two minutes plus a slow 256 KB a second.
pub fn upload_time(bytes: u64) -> Duration {
    Duration::from_secs(120 + bytes / (256 * 1024))
}

/// How long a service may take to answer once a recording is in: ten minutes, or the
/// recording's own length when that is longer; half an hour when the length is not known.
/// A request that waits for its transcript (OpenAI, Gemini) gets this on top of
/// `upload_time`: on the upload time alone, a 25 MB file had 220 s for the upload and the
/// transcript together, and a slow answer timed out after the service had billed it.
pub fn answer_time(seconds: Option<f64>) -> Duration {
    match seconds.filter(|s| s.is_finite() && *s >= 0.0) {
        Some(s) => Duration::from_secs(600).max(Duration::from_secs_f64(s.min(86_400.0))),
        None => Duration::from_secs(1800),
    }
}

/// The address to use: the one given, or `default` when the box was left empty (the box
/// shows the default as its hint, so an empty one means it).
pub fn base_or<'a>(url: &'a str, default: &'a str) -> &'a str {
    if url.trim().is_empty() { default } else { url }
}

impl crate::node::PromptNode {
    /// Uses a picture or speech service that bills for it: a speech-to-text node (every
    /// engine bills, by the minute, the hour or the token), an audio node that is not read
    /// by a voice of this PC, or an image node on Gemini or OpenAI.
    /// Such a node counts against the run's budget and in its estimate like a model call.
    pub fn bills_media(&self) -> bool {
        match self.mode {
            crate::node::NodeMode::Transcribe => true,
            crate::node::NodeMode::Audio => !self.tts_engine.is_default(),
            _ => self.media_provider().is_some(),
        }
    }
}

// ── Audio files ────────────────────────────────────────────────────

/// Extensions treated as recordings (audio, and the video containers CLOVA reads).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "mp3", "m4a", "aac", "ogg", "opus", "flac", "webm", "amr", "mp4", "mpeg", "mpga",
    "aiff", "aif", "ac3", "wma", "mov", "avi", "mkv", "wmv", "flv", "m4v", "mpg",
];

/// Of those, the ones that (also) hold a picture: `filmsound` takes their sound out first.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "avi", "mkv", "webm", "wmv", "flv", "mpg", "mpeg",
];

pub fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_audio(path: &str) -> bool {
    AUDIO_EXTENSIONS.contains(&extension(path).as_str())
}

/// The MIME type of a recording by its extension.
pub fn mime_of(ext: &str) -> &'static str {
    match ext {
        "wav" => "audio/wav",
        "mp3" | "mpga" => "audio/mpeg",
        "mpeg" => "audio/mpeg",
        "m4a" => "audio/m4a",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        "amr" => "audio/amr",
        "aiff" | "aif" => "audio/aiff",
        "ac3" => "audio/ac3",
        "mp4" | "m4v" => "video/mp4",
        "mpg" => "video/mpeg",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        _ => "application/octet-stream",
    }
}

/// What a WAV file's header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    pub format: u16,
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub block_align: u16,
    /// Where the sample data starts, and how many bytes of it there are (cut to what the
    /// file holds and to whole frames: a streamed WAV may say 0 or 0xFFFFFFFF).
    pub data_start: u64,
    pub data_len: u64,
}

impl WavInfo {
    pub fn seconds(&self) -> f64 {
        let per_sec = f64::from(self.rate) * f64::from(self.block_align.max(1));
        if per_sec <= 0.0 {
            0.0
        } else {
            self.data_len as f64 / per_sec
        }
    }

    fn same_format(&self, other: &WavInfo) -> bool {
        (
            self.format,
            self.channels,
            self.rate,
            self.bits,
            self.block_align,
        ) == (
            other.format,
            other.channels,
            other.rate,
            other.bits,
            other.block_align,
        )
    }
}

/// Reads a WAV header from `r` (`size`: the whole file), walking the chunks to `data`.
fn wav_info_from<R: Read + Seek>(r: &mut R, size: u64) -> Result<WavInfo, String> {
    let mut head = [0u8; 12];
    r.read_exact(&mut head)
        .map_err(|_| "WAV 머리가 짧습니다".to_string())?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err("WAV(RIFF) 파일이 아닙니다".to_string());
    }
    let mut pos = 12u64;
    let mut fmt: Option<(u16, u16, u32, u16, u16)> = None;
    loop {
        let mut ch = [0u8; 8];
        if r.read_exact(&mut ch).is_err() {
            return Err("WAV에 data 부분이 없습니다".to_string());
        }
        pos += 8;
        let len = u64::from(u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]));
        match &ch[0..4] {
            b"fmt " => {
                if len < 16 {
                    return Err("WAV fmt 부분이 짧습니다".to_string());
                }
                let mut f = [0u8; 16];
                r.read_exact(&mut f)
                    .map_err(|_| "WAV fmt를 읽지 못했습니다".to_string())?;
                let u16_at = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
                let mut format = u16_at(0);
                let mut read = 16;
                // WAVE_FORMAT_EXTENSIBLE (24-bit, more than two channels): the real format
                // is the first two bytes of the SubFormat GUID, 24 bytes on. A piece's
                // canonical header then names that format (a 16-byte fmt chunk tagged
                // 0xFFFE is no WAV a decoder takes).
                if format == WAVE_EXTENSIBLE && len >= 40 {
                    let mut ext = [0u8; 24];
                    r.read_exact(&mut ext)
                        .map_err(|_| "WAV fmt를 읽지 못했습니다".to_string())?;
                    format = u16::from_le_bytes([ext[8], ext[9]]);
                    read = 40;
                }
                fmt = Some((
                    format,
                    u16_at(2),
                    u32::from_le_bytes([f[4], f[5], f[6], f[7]]),
                    u16_at(14),
                    u16_at(12),
                ));
                let skip = len - read + (len & 1);
                r.seek(SeekFrom::Current(skip as i64))
                    .map_err(|e| e.to_string())?;
                pos += len + (len & 1);
            }
            b"data" => {
                let (format, channels, rate, bits, block_align) =
                    fmt.ok_or_else(|| "WAV fmt가 data보다 뒤에 있습니다".to_string())?;
                if channels == 0 || rate == 0 || block_align == 0 {
                    return Err("WAV 형식 값이 올바르지 않습니다".to_string());
                }
                let room = size.saturating_sub(pos);
                let len = if len == 0 || len == 0xFFFF_FFFF {
                    room
                } else {
                    len.min(room)
                };
                let len = len - len % u64::from(block_align);
                return Ok(WavInfo {
                    format,
                    channels,
                    rate,
                    bits,
                    block_align,
                    data_start: pos,
                    data_len: len,
                });
            }
            _ => {
                let skip = len + (len & 1);
                r.seek(SeekFrom::Current(skip as i64))
                    .map_err(|e| e.to_string())?;
                pos += skip;
                if pos > size {
                    return Err("WAV에 data 부분이 없습니다".to_string());
                }
            }
        }
    }
}

pub fn wav_info_bytes(bytes: &[u8]) -> Result<WavInfo, String> {
    wav_info_from(&mut std::io::Cursor::new(bytes), bytes.len() as u64)
}

pub fn wav_info_file(path: &Path) -> Result<WavInfo, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    wav_info_from(&mut f, size)
}

/// A 44-byte canonical WAV header for `data_len` bytes of samples.
pub fn wav_header(info: &WavInfo, data_len: u64) -> Vec<u8> {
    let data = u32::try_from(data_len).unwrap_or(u32::MAX);
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&info.format.to_le_bytes());
    h.extend_from_slice(&info.channels.to_le_bytes());
    h.extend_from_slice(&info.rate.to_le_bytes());
    let byte_rate = info.rate.saturating_mul(u32::from(info.block_align));
    h.extend_from_slice(&byte_rate.to_le_bytes());
    h.extend_from_slice(&info.block_align.to_le_bytes());
    h.extend_from_slice(&info.bits.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

/// One WAV of the pieces' samples in order. Every piece must have the first one's format:
/// samples of another rate or width joined in would play as noise.
pub fn concat_wavs(pieces: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let mut first: Option<WavInfo> = None;
    let mut data = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let info = wav_info_bytes(piece).map_err(|e| format!("{}번째 조각: {e}", i + 1))?;
        match &first {
            Some(f) if !f.same_format(&info) => {
                return Err(format!(
                    "{}번째 조각의 형식이 다릅니다 ({} Hz·{}채널·{}비트, 처음은 {} Hz·{}채널·{}비트)",
                    i + 1,
                    info.rate,
                    info.channels,
                    info.bits,
                    f.rate,
                    f.channels,
                    f.bits
                ));
            }
            Some(_) => {}
            None => first = Some(info),
        }
        let start = info.data_start as usize;
        data.extend_from_slice(&piece[start..start + info.data_len as usize]);
    }
    let first = first.ok_or_else(|| "합칠 소리가 없습니다".to_string())?;
    if data.len() as u64 > u64::from(u32::MAX - 36) {
        return Err("소리가 너무 깁니다 (WAV 4GB 한도)".to_string());
    }
    let mut out = wav_header(&first, data.len() as u64);
    out.extend_from_slice(&data);
    Ok(out)
}

/// The byte ranges (from the data start) of a WAV's samples cut into pieces that, with a
/// 44-byte header each, are at most `max_bytes`, at whole frames.
pub fn wav_pieces(info: &WavInfo, max_bytes: u64) -> Vec<(u64, u64)> {
    let align = u64::from(info.block_align.max(1));
    let room = max_bytes.saturating_sub(44);
    let step = (room - room % align).max(align);
    let mut out = Vec::new();
    let mut at = 0;
    while at < info.data_len {
        let n = step.min(info.data_len - at);
        out.push((info.data_start + at, n));
        at += n;
    }
    out
}

/// How far before its limit a piece may end, to end in a pause.
const PAUSE_WITHIN_SECS: u64 = 20;
/// The shortest pause looked for, and the step it is looked for in, in thousandths of a second.
const PAUSE_MS: u64 = 300;
const PAUSE_STEP_MS: u64 = 50;

/// `wav_pieces` that end where nobody speaks: the quietest moment of the last seconds before
/// the limit. Cut at the limit itself, the word there was heard as two halves.
pub fn wav_pieces_at_pauses(path: &Path, info: &WavInfo, max_bytes: u64) -> Vec<(u64, u64)> {
    let whole = wav_pieces(info, max_bytes);
    let Ok(mut file) = std::fs::File::open(path) else {
        return whole;
    };
    let Some(step) = whole.first().map(|(_, n)| *n) else {
        return whole;
    };
    let end = info.data_start + info.data_len;
    let mut out = Vec::new();
    let mut at = info.data_start;
    while at < end {
        let mut n = step.min(end - at);
        if at + n < end
            && let Some(pause) = quietest(&mut file, info, at, n)
        {
            n = pause;
        }
        out.push((at, n));
        at += n;
    }
    out
}

/// Where in the last seconds of the `n` bytes from `at` it is quietest, in bytes from `at` at
/// a whole frame. None: samples this cannot read, or a stretch too short to choose in.
fn quietest(file: &mut std::fs::File, info: &WavInfo, at: u64, n: u64) -> Option<u64> {
    let align = u64::from(info.block_align.max(1));
    let per_step = u64::from(info.rate) * PAUSE_STEP_MS / 1000 * align;
    let steps = (PAUSE_WITHIN_SECS * 1000 / PAUSE_STEP_MS).min(n / 2 / per_step.max(1));
    let wide = (PAUSE_MS / PAUSE_STEP_MS) as usize;
    if per_step == 0 || (steps as usize) < wide * 2 {
        return None;
    }
    let from = n - n % align - steps * per_step;
    file.seek(SeekFrom::Start(at + from)).ok()?;
    let mut samples = vec![0u8; (steps * per_step) as usize];
    file.read_exact(&mut samples).ok()?;
    let width = usize::from(info.bits / 8);
    let loud = |s: &[u8]| -> Option<f64> {
        Some(match (info.format, s) {
            (3, [a, b, c, d]) => f64::from(f32::from_le_bytes([*a, *b, *c, *d])).abs(),
            (1, [a]) => (f64::from(*a) - 128.0).abs() / 128.0,
            (1, [a, b]) => f64::from(i16::from_le_bytes([*a, *b])).abs() / 32_768.0,
            (1, [a, b, c]) => {
                f64::from(i32::from_le_bytes([0, *a, *b, *c])).abs() / 2_147_483_648.0
            }
            (1, [a, b, c, d]) => {
                f64::from(i32::from_le_bytes([*a, *b, *c, *d])).abs() / 2_147_483_648.0
            }
            _ => return None,
        })
    };
    let mut levels = Vec::with_capacity(steps as usize);
    for part in samples.chunks_exact(per_step as usize) {
        let mut sum = 0.0;
        for s in part.chunks_exact(width.max(1)) {
            sum += loud(s)?;
        }
        levels.push(sum);
    }
    let sums = levels.windows(wide).map(|w| w.iter().sum::<f64>());
    // The latest of the equally quiet ones: the pieces stay as long as they can.
    let (best, _) = sums
        .enumerate()
        .min_by(|(i, a), (j, b)| a.total_cmp(b).then(j.cmp(i)))?;
    if best + wide == levels.len() {
        // The limit is in the pause.
        return None;
    }
    Some(from + (best as u64 * per_step) + per_step * (wide as u64) / 2)
        .map(|b| b - b % align)
        .filter(|b| *b > 0)
}

/// The tag of WAVE_FORMAT_EXTENSIBLE, whose real format is inside the fmt chunk.
pub const WAVE_EXTENSIBLE: u16 = 0xFFFE;

/// Whether pieces of this WAV can stand on their own behind a canonical 44-byte header:
/// plain samples (PCM, or IEEE float) only. A compressed WAV (ADPCM and the like) needs
/// the extra fields of its fmt chunk, which that header leaves out.
pub fn splits(info: &WavInfo) -> bool {
    matches!(info.format, 1 | 3)
}

/// "12분 30초" / "45초" for a length of speech, in the UI's language.
pub fn duration_text(lang: crate::i18n::Lang, seconds: f64) -> String {
    use crate::i18n::t;
    let s = seconds.max(0.0).round() as u64;
    match (s / 3600, (s % 3600) / 60, s % 60) {
        (0, 0, sec) => t(lang, "{s}초").replace("{s}", &sec.to_string()),
        (0, m, sec) => t(lang, "{m}분 {s}초")
            .replace("{m}", &m.to_string())
            .replace("{s}", &sec.to_string()),
        (h, m, _) => t(lang, "{h}시간 {m}분")
            .replace("{h}", &h.to_string())
            .replace("{m}", &m.to_string()),
    }
}

/// An address the speech services may be reached at: https, or plain http to this PC only
/// (tests and local proxies). A key must not travel in the clear.
pub fn check_base(url: &str, what: &str) -> Result<String, JobError> {
    let url = url.trim().trim_end_matches('/');
    let ok = reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            || (u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
    });
    if ok {
        Ok(url.to_string())
    } else {
        Err(JobError::Other(format!(
            "{what} 주소는 https여야 합니다 (설정에서 확인하세요)"
        )))
    }
}

/// `scheme://host[:port]` of an endpoint (OpenAI and Gemini share the language model's).
pub fn origin_of(endpoint: &str) -> Option<String> {
    let u = reqwest::Url::parse(endpoint.trim()).ok()?;
    let host = u.host_str()?;
    Some(match u.port() {
        Some(p) => format!("{}://{host}:{p}", u.scheme()),
        None => format!("{}://{host}", u.scheme()),
    })
}

#[cfg(test)]
pub(crate) mod fake {
    //! A scripted HTTP/1.1 server on 127.0.0.1 for the speech tests: it records every
    //! request and answers each with what the test's handler returns.
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Debug)]
    pub struct Req {
        pub method: String,
        pub path: String,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
        pub at: std::time::Instant,
    }

    impl Req {
        pub fn header(&self, name: &str) -> Option<&str> {
            let name = name.to_ascii_lowercase();
            self.headers
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.as_str())
        }

        pub fn text(&self) -> String {
            String::from_utf8_lossy(&self.body).to_string()
        }

        pub fn json(&self) -> serde_json::Value {
            serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
        }

        /// The value of a multipart text part.
        pub fn part(&self, name: &str) -> Option<String> {
            let text = self.text();
            let marker = format!("name=\"{name}\"");
            let at = text.find(&marker)?;
            let rest = &text[at..];
            let start = rest.find("\r\n\r\n")? + 4;
            let end = rest[start..].find("\r\n--")?;
            Some(rest[start..start + end].to_string())
        }

        /// The raw bytes of a multipart part.
        pub fn part_bytes(&self, name: &str) -> Option<Vec<u8>> {
            let marker = format!("name=\"{name}\"").into_bytes();
            let b = &self.body;
            let at = b
                .windows(marker.len())
                .position(|w| w == marker.as_slice())?;
            let start = at + b[at..].windows(4).position(|w| w == b"\r\n\r\n")? + 4;
            let end = start + b[start..].windows(4).position(|w| w == b"\r\n--")?;
            Some(b[start..end].to_vec())
        }
    }

    pub struct Reply {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl Reply {
        pub fn json(status: u16, v: serde_json::Value) -> Reply {
            Reply {
                status,
                headers: vec![("content-type".into(), "application/json".into())],
                body: v.to_string().into_bytes(),
            }
        }
        pub fn bytes(status: u16, ctype: &str, body: Vec<u8>) -> Reply {
            Reply {
                status,
                headers: vec![("content-type".into(), ctype.into())],
                body,
            }
        }
        pub fn sse(events: &[&str]) -> Reply {
            let body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
            Reply::bytes(200, "text/event-stream", body.into_bytes())
        }
        pub fn with(mut self, name: &str, value: &str) -> Reply {
            self.headers.push((name.to_string(), value.to_string()));
            self
        }
        /// No answer at all: the connection is closed (a dropped connection).
        pub fn dropped() -> Reply {
            Reply {
                status: 0,
                headers: Vec::new(),
                body: Vec::new(),
            }
        }
    }

    type Handler = dyn Fn(&Req) -> Reply + Send + Sync;

    pub struct Fake {
        pub base: String,
        pub log: Arc<Mutex<Vec<Req>>>,
        addr: std::net::SocketAddr,
        stop: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Fake {
        pub fn start(handler: impl Fn(&Req) -> Reply + Send + Sync + 'static) -> Fake {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let log = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let handler: Arc<Handler> = Arc::new(handler);
            let (log2, stop2) = (Arc::clone(&log), Arc::clone(&stop));
            std::thread::spawn(move || {
                for conn in listener.incoming() {
                    if stop2.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    let Ok(conn) = conn else { continue };
                    let (handler, log) = (Arc::clone(&handler), Arc::clone(&log2));
                    std::thread::spawn(move || serve(conn, &*handler, &log));
                }
            });
            Fake {
                base: format!("http://{addr}"),
                log,
                addr,
                stop,
            }
        }

        pub fn requests(&self) -> Vec<Req> {
            self.log.lock().unwrap().clone()
        }

        pub fn paths(&self) -> Vec<String> {
            self.requests()
                .iter()
                .map(|r| format!("{} {}", r.method, r.path))
                .collect()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = std::net::TcpStream::connect(self.addr);
        }
    }

    fn serve(conn: std::net::TcpStream, handler: &Handler, log: &Mutex<Vec<Req>>) {
        let mut reader = BufReader::new(conn.try_clone().unwrap());
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut it = line.split_whitespace();
        let method = it.next().unwrap_or("").to_string();
        let path = it.next().unwrap_or("").to_string();
        let mut headers = Vec::new();
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).unwrap_or(0) == 0 {
                break;
            }
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        let get = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        let mut body = Vec::new();
        if let Some(n) = get("content-length").and_then(|v| v.parse::<usize>().ok()) {
            body.resize(n, 0);
            let _ = reader.read_exact(&mut body);
        } else if get("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
            loop {
                let mut size = String::new();
                if reader.read_line(&mut size).unwrap_or(0) == 0 {
                    break;
                }
                let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
                if n == 0 {
                    let mut end = String::new();
                    let _ = reader.read_line(&mut end);
                    break;
                }
                let mut chunk = vec![0; n + 2];
                let _ = reader.read_exact(&mut chunk);
                body.extend_from_slice(&chunk[..n]);
            }
        }
        let req = Req {
            method,
            path,
            headers,
            body,
            at: std::time::Instant::now(),
        };
        log.lock().unwrap().push(req.clone());
        let reply = handler(&req);
        if reply.status == 0 {
            let _ = conn.shutdown(std::net::Shutdown::Both);
            return;
        }
        let mut out = format!("HTTP/1.1 {} X\r\n", reply.status);
        for (k, v) in &reply.headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str(&format!(
            "content-length: {}\r\nconnection: close\r\n\r\n",
            reply.body.len()
        ));
        let mut conn = conn;
        let _ = conn.write_all(out.as_bytes());
        let _ = conn.write_all(&reply.body);
        let _ = conn.flush();
    }

    /// A mono 16-bit WAV of `seconds` at `rate` (a quiet ramp, not silence).
    pub fn wav(rate: u32, seconds: f64) -> Vec<u8> {
        let frames = (f64::from(rate) * seconds) as u64;
        let info = super::WavInfo {
            format: 1,
            channels: 1,
            rate,
            bits: 16,
            block_align: 2,
            data_start: 44,
            data_len: frames * 2,
        };
        let mut out = super::wav_header(&info, frames * 2);
        for i in 0..frames {
            out.extend_from_slice(&(((i % 200) as i16 - 100) * 50).to_le_bytes());
        }
        out
    }

    /// A folder for one test's files, removed when dropped.
    pub struct TempDir(pub std::path::PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> TempDir {
            let p = std::env::temp_dir().join(format!(
                "pc_speech_{tag}_{}_{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let p = std::path::PathBuf::from(
                p.display()
                    .to_string()
                    .replace(['(', ')'], "")
                    .replace("ThreadId", "t"),
            );
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }

        pub fn file(&self, name: &str, bytes: &[u8]) -> String {
            let p = self.0.join(name);
            std::fs::write(&p, bytes).unwrap();
            p.display().to_string()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;
    use std::sync::atomic::Ordering;

    /// B7: a stopped upload reads no more of its file, and what stopped it is not asked by
    /// an upload after it.
    #[test]
    fn a_stopped_upload_reads_no_further() {
        let stopped = std::cell::Cell::new(false);
        let mut body = Watched(std::io::repeat(1).take(100));
        let mut piece = [0u8; 10];
        let stop = || stopped.get();
        stoppable(&stop, || {
            assert_eq!(body.read(&mut piece).unwrap(), 10);
            stopped.set(true);
            assert!(body.read(&mut piece).is_err());
        });
        assert_eq!(body.read(&mut piece).unwrap(), 10, "still held to it");
    }

    #[test]
    fn the_gate_lets_one_request_at_a_time_and_spaces_them() {
        let gate = std::sync::Arc::new(Gate::new(Duration::from_millis(120)));
        let starts = std::sync::Arc::new(Mutex::new(Vec::new()));
        let live = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (gate, starts, live) = (gate.clone(), starts.clone(), live.clone());
                std::thread::spawn(move || {
                    let deadline = Instant::now() + Duration::from_secs(10);
                    let _turn = gate.enter(deadline, &mut || false).unwrap();
                    let now = live.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(now, 0, "two requests at once");
                    starts.lock().unwrap().push(Instant::now());
                    std::thread::sleep(Duration::from_millis(30));
                    live.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let mut s = starts.lock().unwrap().clone();
        s.sort();
        for w in s.windows(2) {
            // Each start is at least the spacing after the previous request ended.
            assert!(
                w[1] - w[0] >= Duration::from_millis(150),
                "{:?}",
                w[1] - w[0]
            );
        }
        // A cancel and a deadline end the wait.
        let _held = gate
            .enter(Instant::now() + Duration::from_secs(1), &mut || false)
            .unwrap();
        assert_eq!(
            gate.enter(Instant::now() + Duration::from_secs(5), &mut || true)
                .err(),
            Some(Stop::Cancelled)
        );
        assert_eq!(
            gate.enter(Instant::now() + Duration::from_millis(60), &mut || false)
                .err(),
            Some(Stop::Timeout)
        );
    }

    // The live spacing keeps above the plan's one request a second.
    const _: () = assert!(GNANI_SPACING.as_millis() >= 1050);

    /// The live waits follow the services' guidance: Gnani batch status every 10 s, RTZR
    /// and CLOVA every 5 s (faster draws RTZR's A0003), 2 s after a 429 without Retry-After.
    #[test]
    fn live_waits_follow_the_services() {
        let live = Pace::LIVE;
        assert_eq!(live.poll_gnani, Duration::from_secs(10));
        assert_eq!(live.poll_rtzr, Duration::from_secs(5));
        assert_eq!(live.poll_clova, Duration::from_secs(5));
        assert_eq!(live.retry_wait, Duration::from_secs(2));
        assert!(live.max_retries >= 1 && live.max_retries <= 5);
    }

    /// V7: a request that waits for its transcript gets time for the recording's length,
    /// not only for its bytes (25 MB had 220 s for the upload and the answer together).
    #[test]
    fn a_transcript_request_waits_as_long_as_its_recording() {
        assert_eq!(upload_time(25 * 1024 * 1024), Duration::from_secs(220));
        assert_eq!(answer_time(Some(30.0)), Duration::from_secs(600));
        assert_eq!(answer_time(Some(1_500.0)), Duration::from_secs(1_500));
        assert_eq!(answer_time(None), Duration::from_secs(1_800));
        assert_eq!(answer_time(Some(f64::NAN)), Duration::from_secs(1_800));
    }

    #[test]
    fn error_bodies_of_every_shape_read_as_one_line() {
        assert_eq!(
            error_text(
                r#"{"error":{"message":"bad key","type":"auth","param":null,"code":"MISSING_API_KEY"}}"#
            ),
            "MISSING_API_KEY: bad key"
        );
        assert_eq!(
            error_text(
                r#"{"detail":{"error_code":"RATE_LIMITED","message":"Only 1 active request","status_code":429}}"#
            ),
            "RATE_LIMITED: Only 1 active request"
        );
        assert_eq!(
            error_text(
                r#"{"success":false,"error":{"type":"MAX_AUDIO_DURATION_EXCEEDED","message":"too long"}}"#
            ),
            "MAX_AUDIO_DURATION_EXCEEDED: too long"
        );
        assert_eq!(
            error_text(r#"{"error":"timeout","code":"UPSTREAM_TIMEOUT","message":"upstream"}"#),
            "UPSTREAM_TIMEOUT: upstream"
        );
        assert_eq!(
            error_text(r#"{"code":"H0002","msg":"invalid token"}"#),
            "H0002: invalid token"
        );
        assert_eq!(
            error_text(r#"{"result":"ERROR_INVALID_SECRET","message":"no"}"#),
            "ERROR_INVALID_SECRET: no"
        );
        assert_eq!(
            error_text(r#"{"success":false,"message":"bad text"}"#),
            "bad text"
        );
        assert_eq!(error_text("plain gateway text"), "plain gateway text");
        assert_eq!(
            scrub("key SECRET-1 echoed", &["SECRET-1".into()]),
            "key *** echoed"
        );
    }

    /// A 429 waits for Retry-After (or the default wait) and tries again, a bounded number
    /// of times; a quota 429 is not tried again.
    #[test]
    fn a_rate_limit_is_waited_out_and_a_quota_is_not() {
        let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n2 = n.clone();
        let fake = Fake::start(move |r| {
            if r.path == "/quota" {
                return Reply::json(
                    429,
                    serde_json::json!({"error":{"code":"daily_token_quota_exceeded","message":"100K"}}),
                );
            }
            match n2.fetch_add(1, Ordering::SeqCst) {
                0 => Reply::json(
                    429,
                    serde_json::json!({"detail":{"error_code":"RATE_LIMITED","message":"wait"}}),
                )
                .with("retry-after", "1"),
                1 => Reply::json(429, serde_json::json!({"detail":"busy"})),
                _ => Reply::json(200, serde_json::json!({"ok": true})),
            }
        });
        let gate = Gate::new(Duration::from_millis(10));
        let t = Try {
            gate: Some(&gate),
            pace: Pace::FAST,
            deadline: Instant::now() + Duration::from_secs(20),
            stop: &|| false,
            secrets: &[],
            final_codes: &["daily_token_quota_exceeded"],
        };
        let client = crate::http::api_client(Duration::from_secs(5)).unwrap();
        let url = format!("{}/x", fake.base);
        let held = send(&t, &mut || Ok(client.get(&url))).unwrap();
        assert_eq!(json_of(held, &[]).unwrap()["ok"], true);
        let times: Vec<Instant> = fake.requests().iter().map(|r| r.at).collect();
        assert_eq!(times.len(), 3);
        assert!(
            times[1] - times[0] >= Duration::from_millis(950),
            "Retry-After: 1 s"
        );
        assert!(
            times[2] - times[1] >= Duration::from_millis(40),
            "default wait"
        );
        let url = format!("{}/quota", fake.base);
        let e = send(&t, &mut || Ok(client.get(&url))).err().unwrap();
        assert!(
            matches!(&e, JobError::ApiStatus(429, m) if m.contains("daily_token")),
            "{e:?}"
        );
        assert_eq!(fake.requests().len(), 4, "a quota was tried again");
    }

    #[test]
    fn wav_headers_are_read_joined_and_cut_at_frames() {
        let a = fake::wav(24_000, 0.5);
        let b = fake::wav(24_000, 0.25);
        let info = wav_info_bytes(&a).unwrap();
        assert_eq!((info.rate, info.channels, info.bits), (24_000, 1, 16));
        assert!((info.seconds() - 0.5).abs() < 1e-6);
        let joined = concat_wavs(&[a.clone(), b.clone()]).unwrap();
        let j = wav_info_bytes(&joined).unwrap();
        assert!((j.seconds() - 0.75).abs() < 1e-6);
        assert_eq!(
            u32::from_le_bytes(joined[4..8].try_into().unwrap()) as usize,
            joined.len() - 8,
            "RIFF size"
        );
        assert_eq!(&joined[44..], [&a[44..], &b[44..]].concat().as_slice());
        // Another rate is refused, not joined as noise.
        let c = fake::wav(16_000, 0.1);
        assert!(concat_wavs(&[a.clone(), c]).unwrap_err().contains("2번째"));
        // A streamed header (size unknown) and an extra chunk before data.
        let mut streamed = a.clone();
        streamed[40..44].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(wav_info_bytes(&streamed).unwrap().data_len, 24_000);
        let mut listed = a[..36].to_vec();
        listed.extend_from_slice(b"LIST\x03\x00\x00\x00abc\x00");
        listed.extend_from_slice(&a[36..]);
        let l = wav_info_bytes(&listed).unwrap();
        assert_eq!((l.data_start, l.data_len), (56, 24_000));
        assert!(wav_info_bytes(b"not a wav at all").is_err());
        // Pieces at whole frames, each a WAV within the limit.
        let pieces = wav_pieces(&info, 1_001);
        assert!(pieces.iter().all(|(_, n)| n % 2 == 0 && n + 44 <= 1_001));
        assert_eq!(pieces.iter().map(|(_, n)| n).sum::<u64>(), 24_000);
    }

    /// 12-31: a long recording is cut where nobody speaks, not in the middle of a word.
    #[test]
    fn a_long_recording_is_cut_in_a_pause() {
        let dir = TempDir::new("pause");
        // 8 kHz, 16 bits: a voice all the way, silent from 52.0 to 52.6 s and, further from
        // the limit than is looked, from 10 to 12 s.
        let mut bytes = fake::wav(8_000, 100.0);
        for i in 0..800_000usize {
            let secs = i as f64 / 8_000.0;
            let quiet = (52.0..52.6).contains(&secs) || (10.0..12.0).contains(&secs);
            let v: i16 = if quiet { 3 } else { 9_000 - (i % 7) as i16 };
            bytes[44 + i * 2..46 + i * 2].copy_from_slice(&v.to_le_bytes());
        }
        let path = dir.file("a.wav", &bytes);
        let info = wav_info_bytes(&bytes).unwrap();
        let most = 60 * 16_000 + 44;
        let pieces = wav_pieces_at_pauses(Path::new(&path), &info, most);
        let cut = (pieces[0].1 as f64) / 16_000.0;
        assert!((52.1..52.5).contains(&cut), "{cut}");
        assert_eq!(pieces.iter().map(|(_, n)| n).sum::<u64>(), info.data_len);
        assert!(
            pieces
                .iter()
                .all(|(at, n)| at % 2 == 0 && n % 2 == 0 && n + 44 <= most)
        );
        assert_eq!(pieces[1].0, pieces[0].0 + pieces[0].1);
        // Samples it cannot read are cut where they were.
        let odd = WavInfo { format: 7, ..info };
        assert_eq!(
            wav_pieces_at_pauses(Path::new(&path), &odd, most),
            wav_pieces(&odd, most)
        );
    }

    #[test]
    fn a_multipart_body_streams_its_file_part() {
        let dir = TempDir::new("mp");
        let path = dir.file("회의 1.wav", b"0123456789");
        assert_eq!(header_safe("a\"b\r\n"), "a_b__");
        let mp = Multipart::new()
            .text("model", "m1")
            .json("config", &serde_json::json!({"a": 1}))
            .file("file", Path::new(&path), "audio/wav", 2, 5);
        let (ctype, body) = mp.body().unwrap();
        assert!(ctype.starts_with("multipart/form-data; boundary="));
        let bytes = body.as_bytes().map(<[u8]>::to_vec);
        // A streamed body has no bytes to borrow; read it through a request instead.
        assert!(bytes.is_none());
        let fake = Fake::start(|_| Reply::json(200, serde_json::json!({})));
        let client = crate::http::api_client(Duration::from_secs(5)).unwrap();
        let mp = Multipart::new()
            .text("model", "m1")
            .json("config", &serde_json::json!({"a": 1}))
            .file("file", Path::new(&path), "audio/wav", 2, 5);
        let (ctype, body) = mp.body().unwrap();
        client
            .post(format!("{}/up", fake.base))
            .header("content-type", ctype)
            .body(body)
            .send()
            .unwrap();
        let r = &fake.requests()[0];
        assert_eq!(r.part("model").as_deref(), Some("m1"));
        assert_eq!(r.part("config").as_deref(), Some(r#"{"a":1}"#));
        assert_eq!(r.part_bytes("file").unwrap(), b"23456");
        assert!(r.text().contains("filename=\"회의 1.wav\""), "{}", r.text());
    }

    #[test]
    fn gnani_choices_stay_inside_what_the_api_takes() {
        let mut g = GnaniSpeech {
            tts_model: "timbre-v2.5".into(),
            tts_voice: "Avinash".into(),
            tts_speed: 1.3,
            stt_language: "ko-KR".into(),
            speakers: 20,
            ..GnaniSpeech::default()
        };
        g.sanitize();
        assert_eq!(g.tts_voice, "Kaveri", "a v3.0 voice on v2.5");
        assert_eq!(g.tts_speed, 1.15);
        assert_eq!(g.stt_language, "en-IN", "Korean is not a Gnani language");
        assert_eq!(g.speakers, 8);
        assert_eq!(tts_speed_for("timbre-v3.0", 0.9), 0.8);
        assert_eq!(tts_speed_for("timbre-v3.0", 1.15), 1.2);
        assert_eq!(gnani_voices("timbre-v3.0").len(), 34);
        assert_eq!(gnani_voices("timbre-v2.5").len(), 42);
        let mut multi = GnaniSpeech {
            stt_language: "hi-IN,ta-IN".into(),
            ..GnaniSpeech::default()
        };
        multi.sanitize();
        assert_eq!(multi.stt_language, "hi-IN,ta-IN");
        assert!(!SttEngine::Gnani.korean() && SttEngine::Rtzr.korean());
        assert!(check_base("http://evil.example", "x").is_err());
        assert!(check_base("https://api.vachana.ai/", "x").is_ok());
        assert!(check_base("http://127.0.0.1:9", "x").is_ok());
        assert_eq!(
            origin_of("http://127.0.0.1:81/v1/responses").as_deref(),
            Some("http://127.0.0.1:81")
        );
        assert_eq!(duration_text(crate::i18n::Lang::Ko, 750.0), "12분 30초");
        assert_eq!(duration_text(crate::i18n::Lang::En, 750.0), "12m 30s");
        assert_eq!(duration_text(crate::i18n::Lang::En, 7300.0), "2h 1m");
        assert_eq!(duration_text(crate::i18n::Lang::De, 45.0), "45 s");
    }
}
