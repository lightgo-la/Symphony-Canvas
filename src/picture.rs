//! Pictures for image nodes: Pollinations (free, one at a time), Gemini and OpenAI (with the
//! language model settings' keys, billed per picture).

use crate::llm::{ImageInput, Usage};
use crate::run::{JobError, JobResult};
use crate::speech::{self, Gate, Pace, Try};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Who makes an image node's picture.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ImageEngine {
    /// Free and without a key: one picture every 45 seconds per network, at most 768 px.
    #[default]
    Pollinations,
    Gemini,
    OpenAi,
}

impl ImageEngine {
    pub const ALL: [ImageEngine; 3] = [Self::Pollinations, Self::Gemini, Self::OpenAi];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Pollinations => "Pollinations.ai",
            Self::Gemini => "Google Gemini",
            Self::OpenAi => "OpenAI",
        }
    }

    /// The provider whose key pays for it.
    pub fn provider(&self) -> Option<crate::store::Provider> {
        match self {
            Self::Pollinations => None,
            Self::Gemini => Some(crate::store::Provider::Gemini),
            Self::OpenAi => Some(crate::store::Provider::OpenAi),
        }
    }
}

/// Width to height.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Aspect {
    /// The service picks (a reference picture's own shape, or square).
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "3:2")]
    Photo,
    #[serde(rename = "2:3")]
    PhotoTall,
    #[serde(rename = "4:3")]
    Screen,
    #[serde(rename = "3:4")]
    ScreenTall,
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "9:16")]
    Tall,
}

impl Aspect {
    pub const ALL: [Aspect; 8] = [
        Self::Auto,
        Self::Square,
        Self::Photo,
        Self::PhotoTall,
        Self::Screen,
        Self::ScreenTall,
        Self::Wide,
        Self::Tall,
    ];

    pub fn ratio(&self) -> Option<(u32, u32)> {
        Some(match self {
            Self::Auto => return None,
            Self::Square => (1, 1),
            Self::Photo => (3, 2),
            Self::PhotoTall => (2, 3),
            Self::Screen => (4, 3),
            Self::ScreenTall => (3, 4),
            Self::Wide => (16, 9),
            Self::Tall => (9, 16),
        })
    }

    /// "16:9", as Gemini takes it.
    pub fn text(&self) -> Option<String> {
        self.ratio().map(|(w, h)| format!("{w}:{h}"))
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ImageSize {
    #[default]
    #[serde(rename = "1K")]
    K1,
    #[serde(rename = "2K")]
    K2,
    #[serde(rename = "4K")]
    K4,
}

impl ImageSize {
    pub const ALL: [ImageSize; 3] = [Self::K1, Self::K2, Self::K4];

    pub fn text(&self) -> &'static str {
        match self {
            Self::K1 => "1K",
            Self::K2 => "2K",
            Self::K4 => "4K",
        }
    }
}

/// OpenAI's rendering quality (it sets the price).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ImageQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl ImageQuality {
    pub const ALL: [ImageQuality; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn key(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// An image node's own choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageOpts {
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub engine: ImageEngine,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub aspect: Aspect,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub size: ImageSize,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub quality: ImageQuality,
    #[serde(default)]
    pub transparent: bool,
    /// Linked nodes' pictures go along as references (Gemini and OpenAI).
    #[serde(default = "yes")]
    pub references: bool,
    /// The card's own picture goes along first: the prompt changes it.
    #[serde(default)]
    pub refine: bool,
}

fn yes() -> bool {
    true
}

impl Default for ImageOpts {
    fn default() -> Self {
        Self {
            engine: ImageEngine::default(),
            aspect: Aspect::default(),
            size: ImageSize::default(),
            quality: ImageQuality::default(),
            transparent: false,
            references: true,
            refine: false,
        }
    }
}

impl ImageOpts {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub const GEMINI_MODELS: [&str; 3] = [
    "gemini-nano-banana-3",
    "gemini-3.1-flash-lite-image",
    "gemini-3-pro-image",
];
pub const OPENAI_MODELS: [&str; 2] = ["gpt-image-2.6-flare", "gpt-image-2.6-sunburst"];

/// This PC's picture settings (never taken from an opened document).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ImageConfig {
    #[serde(default = "gemini_model")]
    pub gemini_model: String,
    #[serde(default = "openai_model")]
    pub openai_model: String,
}

fn gemini_model() -> String {
    GEMINI_MODELS[0].to_string()
}

fn openai_model() -> String {
    OPENAI_MODELS[0].to_string()
}

impl ImageConfig {
    pub fn model(&self, engine: ImageEngine) -> &str {
        match engine {
            ImageEngine::Pollinations => "",
            ImageEngine::Gemini => self.gemini_model.trim(),
            ImageEngine::OpenAi => self.openai_model.trim(),
        }
    }
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            gemini_model: gemini_model(),
            openai_model: openai_model(),
        }
    }
}

/// Where the paid picture and voice engines are reached, with the language model settings'
/// addresses and keys. No `Debug`: it holds keys.
#[derive(Clone, Default)]
pub struct MediaAccess {
    pub gemini_endpoint: String,
    pub gemini_key: Option<String>,
    pub openai_endpoint: String,
    pub openai_key: Option<String>,
}

// ── The free service's turns ───────────────────────────────────────

const FREE_BASE: &str = "https://image.pollinations.ai";
/// Characters of the text that go to the free service (they travel in the address).
pub const FREE_CHARS: usize = 500;
/// One picture's turn: 45 seconds of waiting and the time it takes to make.
const FREE_TURN: Duration = Duration::from_secs(70);

/// The free service takes one picture per 45 seconds from a network and refuses the next.
fn free_gate() -> &'static Gate {
    static GATE: Gate = Gate::new(if cfg!(test) {
        Duration::from_millis(20)
    } else {
        Duration::from_secs(46)
    });
    &GATE
}

static WAITING: AtomicUsize = AtomicUsize::new(0);

/// A place in the free service's line, held until the picture is made or given up.
pub struct Queued(usize);

impl Queued {
    pub fn join() -> Self {
        Self(WAITING.fetch_add(1, Ordering::SeqCst))
    }
}

impl Drop for Queued {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, Ordering::SeqCst);
    }
}

// ── The job ────────────────────────────────────────────────────────

pub struct PictureJob {
    pub opts: ImageOpts,
    pub models: ImageConfig,
    pub access: MediaAccess,
    /// Reference picture files, the one to change first.
    pub references: Vec<String>,
    pub text: String,
    pub stem: String,
    pub seed: u32,
    pub free_base: String,
    queued: Option<Queued>,
}

/// A picture as the service sent it.
struct Made {
    bytes: Vec<u8>,
    usage: Option<Usage>,
    cost: Option<f64>,
}

/// The largest reference pictures together (requests stop at 20 MB, and base64 adds a third).
const MAX_REFERENCE_BYTES: u64 = 14 * 1024 * 1024;
const MAX_REFERENCES: usize = 8;

/// A request that may have been taken, and billed, is not sent again by itself.
const UNSURE: &str = "답을 받기 전에 연결이 끊겼거나 시간이 지났습니다. 이미 청구됐을 수 있어 자동으로 다시 보내지 않았습니다";

/// A failed send of a request that is paid for: only one that never got there may be sent
/// again without asking.
pub(crate) fn paid_send_failed(e: reqwest::Error, secrets: &[String]) -> JobError {
    if e.is_connect() {
        speech::send_failed(e, secrets)
    } else {
        JobError::Other(UNSURE.to_string())
    }
}

/// `inner`, with what the call was billed all the same.
pub(crate) fn spent(inner: JobError, usage: Option<Usage>, cost: Option<f64>) -> JobError {
    match usage {
        Some(u) => JobError::SpentPriced(Box::new(inner), u, cost),
        None => inner,
    }
}

/// Why Gemini gave no answer: a filter, or the reason it names.
pub(crate) fn gemini_refusal(v: &serde_json::Value) -> Option<String> {
    let blocked = v["promptFeedback"]["blockReason"].as_str();
    let finish = v["candidates"][0]["finishReason"]
        .as_str()
        .filter(|f| !matches!(*f, "STOP" | "MAX_TOKENS" | "FINISH_REASON_UNSPECIFIED"));
    blocked.or(finish).map(str::to_string)
}

impl PictureJob {
    pub fn new(opts: ImageOpts, models: ImageConfig, access: MediaAccess) -> Self {
        Self {
            opts,
            models,
            access,
            references: Vec::new(),
            text: String::new(),
            stem: String::new(),
            seed: 0,
            free_base: FREE_BASE.to_string(),
            queued: (opts.engine == ImageEngine::Pollinations).then(Queued::join),
        }
    }

    pub fn model(&self) -> &str {
        self.models.model(self.opts.engine)
    }

    /// How long the job may take: the free service's line in front of it, or a large
    /// picture's five minutes.
    pub fn limit(&self, node: Duration) -> Duration {
        let own = (node * 3).max(Duration::from_secs(120));
        match &self.queued {
            Some(q) => own + FREE_TURN * (q.0 as u32 + 1),
            None if self.opts.size == ImageSize::K1 => own,
            None => own.max(Duration::from_secs(300)),
        }
    }

    /// Makes the picture and saves it. The answer is the saved file's path.
    pub fn run(self, limit: Duration, stop: &dyn Fn() -> bool) -> JobResult {
        let made = match self.opts.engine {
            ImageEngine::Pollinations => self.free(limit, stop),
            ImageEngine::Gemini => self.gemini(limit, stop),
            ImageEngine::OpenAi => self.openai(limit, stop),
        };
        let Made { bytes, usage, cost } = match made {
            Ok(m) => m,
            Err(e) => return JobResult::Error(e),
        };
        // Cancelled or timed out: nothing is saved (a retry made the same file next to it),
        // but a picture that was paid for still counts.
        if stop() {
            return JobResult::Error(spent(JobError::Cancelled, usage, cost));
        }
        let Some(ext) = crate::media::sniff_image_ext(&bytes) else {
            let e = JobError::Parse("이미지 형식을 알 수 없음".to_string());
            return JobResult::Error(spent(e, usage, cost));
        };
        let bytes = crate::aimark::marked(ext, bytes);
        match crate::media::save_media(&self.stem, ext, &bytes) {
            Err(e) => JobResult::Error(spent(JobError::Other(e), usage, cost)),
            Ok(p) => {
                let text = p.display().to_string();
                if self.opts.engine == ImageEngine::Pollinations {
                    JobResult::Text(text)
                } else {
                    JobResult::Priced {
                        text,
                        usage,
                        model: self.model().to_string(),
                        cost,
                    }
                }
            }
        }
    }

    fn free(&self, limit: Duration, stop: &dyn Fn() -> bool) -> Result<Made, JobError> {
        let deadline = Instant::now() + limit;
        let prompt: String = self.text.chars().take(FREE_CHARS).collect();
        let (w, h) = free_pixels(self.opts.aspect);
        let url = crate::media::image_url(&self.free_base, &prompt, self.seed, w, h);
        let client =
            crate::http::shared_client(Duration::from_secs(120)).map_err(JobError::Network)?;
        // Held through the waits below: another program on this network may have taken the
        // turn, and the next node would only be refused as well.
        let _turn = free_gate().enter(deadline, &mut || stop())?;
        let mut tries = 0;
        loop {
            let resp = client
                .get(&url)
                .send()
                .map_err(|e| speech::send_failed(e, &[]))?;
            let status = resp.status().as_u16();
            if resp.status().is_success() {
                let bytes = resp.bytes().map_err(|e| speech::send_failed(e, &[]))?;
                return Ok(Made {
                    bytes: bytes.to_vec(),
                    usage: None,
                    cost: None,
                });
            }
            let wait = crate::llm::retry_after(resp.headers());
            let msg = speech::error_line(&resp.text().unwrap_or_default(), &[]);
            let Some(wait) = wait.filter(|_| matches!(status, 402 | 429)) else {
                return Err(JobError::ApiStatus(status, msg));
            };
            let wait = Duration::from_secs(wait.max(1));
            tries += 1;
            if tries > 3 || Instant::now() + wait >= deadline {
                return Err(JobError::Throttled(status, msg, wait.as_secs()));
            }
            speech::pause(wait, deadline, stop)?;
        }
    }

    /// The reference pictures, read. Too large together is an error: cut down, the picture
    /// asked about would silently be another one.
    fn reference_images(&self) -> Result<Vec<ImageInput>, JobError> {
        // Too many as well: the ninth was left out without a word (12-27, D7).
        if self.references.len() > MAX_REFERENCES {
            return Err(JobError::Other(format!(
                "이미지는 한 노드에 {MAX_IMAGES}장까지 보낼 수 있습니다",
                MAX_IMAGES = MAX_REFERENCES
            )));
        }
        let mut total = 0;
        self.references
            .iter()
            .map(|p| {
                let path = Path::new(p);
                total += std::fs::metadata(path).map_or(0, |m| m.len());
                if total > MAX_REFERENCE_BYTES {
                    return Err(JobError::Other(
                        "참고 그림이 너무 큽니다 (모두 합쳐 14MB까지)".to_string(),
                    ));
                }
                ImageInput::from_any_file(path).map_err(JobError::Other)
            })
            .collect()
    }

    /// Sends one paid request and reads its JSON.
    fn post(
        &self,
        limit: Duration,
        stop: &dyn Fn() -> bool,
        key: &str,
        request: &dyn Fn(&reqwest::blocking::Client) -> reqwest::blocking::RequestBuilder,
    ) -> Result<serde_json::Value, JobError> {
        let client = crate::http::api_client(limit).map_err(JobError::Network)?;
        let secrets = vec![key.to_string()];
        let t = Try {
            gate: None,
            pace: Pace::for_app(),
            deadline: Instant::now() + limit,
            stop,
            secrets: &secrets,
            final_codes: FINAL_CODES,
        };
        let held = speech::send_or(&t, &mut || Ok(request(&client)), &|e| {
            paid_send_failed(e, &secrets)
        })?;
        let body = held
            .resp
            .text()
            .map_err(|_| JobError::Other(UNSURE.to_string()))?;
        serde_json::from_str(&body).map_err(|e| JobError::Parse(e.to_string()))
    }

    fn gemini(&self, limit: Duration, stop: &dyn Fn() -> bool) -> Result<Made, JobError> {
        let key = key_of(&self.access.gemini_key)?;
        let url = gemini_url(&self.access.gemini_endpoint, self.model())?;
        let mut parts: Vec<serde_json::Value> = self
            .reference_images()?
            .iter()
            .map(|i| serde_json::json!({"inlineData": {"mimeType": i.media_type, "data": i.data}}))
            .collect();
        parts.push(serde_json::json!({"text": self.text}));
        let mut image = serde_json::json!({"imageSize": self.opts.size.text()});
        if let Some(a) = self.opts.aspect.text() {
            image["aspectRatio"] = a.into();
        }
        if self.opts.transparent {
            image["background"] = "TRANSPARENT".into();
        }
        let body = serde_json::json!({
            "contents": [{"role": "user", "parts": parts}],
            "store": false,
            "generationConfig": {"responseModalities": ["TEXT", "IMAGE"], "imageConfig": image},
        });
        let v = self.post(limit, stop, key, &|c| {
            c.post(&url).header("x-goog-api-key", key).json(&body)
        })?;
        let (usage, cost) = gemini_bill(self.model(), &v["usageMetadata"]);
        // The pictures it drew on the way come marked as thoughts; the last one is the answer.
        let picture = v["candidates"][0]["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["thought"] != true)
            .filter_map(|p| p["inlineData"]["data"].as_str())
            .next_back();
        let Some(data) = picture else {
            let why = gemini_refusal(&v).unwrap_or_else(|| "NO_IMAGE".to_string());
            return Err(spent(no_picture(&why), usage, cost));
        };
        decoded(data, usage, cost)
    }

    fn openai(&self, limit: Duration, stop: &dyn Fn() -> bool) -> Result<Made, JobError> {
        let key = key_of(&self.access.openai_key)?;
        let base = speech::origin_of(&self.access.openai_endpoint)
            .ok_or_else(|| JobError::Other("OpenAI 주소가 올바르지 않습니다".to_string()))?;
        let base = speech::check_base(&base, "OpenAI")?;
        let images = self.reference_images()?;
        let mut body = serde_json::json!({
            "model": self.model(),
            "prompt": self.text,
            "n": 1,
            "size": openai_size(self.opts.aspect, self.opts.size),
            "quality": self.opts.quality.key(),
            "output_format": "png",
        });
        if self.opts.transparent {
            body["background"] = "transparent".into();
        }
        let path = if images.is_empty() {
            "generations"
        } else {
            body["images"] = images
                .iter()
                .map(|i| {
                    serde_json::json!({
                        "image_url": format!("data:{};base64,{}", i.media_type, i.data)
                    })
                })
                .collect::<Vec<_>>()
                .into();
            // An edit is kept with the service unless it is told not to.
            body["store"] = false.into();
            "edits"
        };
        let url = format!("{base}/v1/images/{path}");
        let v = self.post(limit, stop, key, &|c| {
            c.post(&url).bearer_auth(key).json(&body)
        })?;
        let (usage, cost) = openai_bill(self.model(), &v["usage"]);
        match v["data"][0]["b64_json"].as_str() {
            Some(data) => decoded(data, usage, cost),
            None => Err(spent(no_picture("no image"), usage, cost)),
        }
    }
}

/// Codes of a 429 that waiting does not fix.
pub(crate) const FINAL_CODES: &[&str] =
    &["insufficient_quota", "billing_hard_limit_reached", "PerDay"];

pub(crate) fn key_of(key: &Option<String>) -> Result<&str, JobError> {
    key.as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or(JobError::MissingKey)
}

/// The `generateContent` address of `model` at the Gemini endpoint of the settings.
pub(crate) fn gemini_url(endpoint: &str, model: &str) -> Result<String, JobError> {
    let model = model.trim().trim_start_matches("models/");
    let named = !model.is_empty()
        && !model.starts_with('.')
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
    if !named {
        return Err(JobError::Other(format!(
            "Gemini 모델 이름이 올바르지 않습니다: {model}"
        )));
    }
    let base = speech::origin_of(endpoint)
        .ok_or_else(|| JobError::Other("Gemini 주소가 올바르지 않습니다".to_string()))?;
    speech::check_base(&base, "Gemini")?;
    Ok(endpoint.trim().replace("{model}", model))
}

fn no_picture(why: &str) -> JobError {
    JobError::Refused(format!("그림을 만들지 않았습니다 ({why})"))
}

fn decoded(data: &str, usage: Option<Usage>, cost: Option<f64>) -> Result<Made, JobError> {
    match crate::mcpwire::decode_base64(data) {
        Some(bytes) if !bytes.is_empty() => Ok(Made { bytes, usage, cost }),
        _ => Err(spent(
            JobError::Parse("이미지 형식을 알 수 없음".to_string()),
            usage,
            cost,
        )),
    }
}

/// What the free service is asked for: it fits every picture within 768 by 768.
fn free_pixels(aspect: Aspect) -> (u32, u32) {
    let (w, h) = aspect.ratio().unwrap_or((1, 1));
    let long = w.max(h);
    (768 * w / long, 768 * h / long)
}

/// `WIDTHxHEIGHT` for OpenAI: edges in 16s up to 3,840, at most 8,294,400 pixels.
pub fn openai_size(aspect: Aspect, size: ImageSize) -> String {
    match openai_pixels(aspect, size) {
        Some((w, h)) => format!("{w}x{h}"),
        None => "auto".to_string(),
    }
}

fn openai_pixels(aspect: Aspect, size: ImageSize) -> Option<(u32, u32)> {
    let ratio = match (aspect.ratio(), size) {
        (None, ImageSize::K1) => return None,
        (r, _) => r.unwrap_or((1, 1)),
    };
    // Whole steps of the ratio that are multiples of 16 on both edges.
    let step = (ratio.0 * 16, ratio.1 * 16);
    let edge = match size {
        ImageSize::K1 => 1_536,
        ImageSize::K2 => 2_048,
        ImageSize::K4 => 3_840,
    };
    let long = if aspect == Aspect::Square && size == ImageSize::K1 {
        1_024
    } else {
        edge
    };
    let mut n = long / step.0.max(step.1);
    while u64::from(step.0 * n) * u64::from(step.1 * n) > 8_294_400 {
        n -= 1;
    }
    Some((step.0 * n, step.1 * n))
}

// ── Prices ─────────────────────────────────────────────────────────

/// USD per million tokens: text and picture in, text out, picture out (2026-12-23).
struct Rates {
    text_in: f64,
    image_in: f64,
    text_out: f64,
    image_out: f64,
}

fn rates(model: &str) -> Option<Rates> {
    let r = |text_in, image_in, text_out, image_out| {
        Some(Rates {
            text_in,
            image_in,
            text_out,
            image_out,
        })
    };
    match model.trim().trim_start_matches("models/") {
        "gemini-nano-banana-3" | "gemini-nano-banana-2.1" => r(1.50, 1.50, 7.50, 30.0),
        "gemini-3.1-flash-lite-image" => r(0.25, 0.25, 1.50, 30.0),
        "gemini-3-pro-image" => r(2.0, 2.0, 12.0, 120.0),
        "gpt-image-2.6-flare" | "gpt-image-2.6-sunburst" => r(5.0, 8.0, 30.0, 30.0),
        _ => None,
    }
}

fn priced(model: &str, text_in: u64, image_in: u64, text_out: u64, image_out: u64) -> Option<f64> {
    rates(model).map(|r| {
        (text_in as f64 * r.text_in
            + image_in as f64 * r.image_in
            + text_out as f64 * r.text_out
            + image_out as f64 * r.image_out)
            / 1_000_000.0
    })
}

fn gemini_bill(model: &str, u: &serde_json::Value) -> (Option<Usage>, Option<f64>) {
    if !u.is_object() {
        return (None, None);
    }
    let n = |key: &str| u[key].as_u64().unwrap_or(0);
    let (input, answer, thoughts) = (
        n("promptTokenCount"),
        n("candidatesTokenCount"),
        n("thoughtsTokenCount"),
    );
    // Without the split, all of the answer counts as picture (the dear side).
    let pictures = u["candidatesTokensDetails"]
        .as_array()
        .map_or(answer, |d| {
            d.iter()
                .filter(|p| p["modality"] == "IMAGE")
                .filter_map(|p| p["tokenCount"].as_u64())
                .sum()
        })
        .min(answer);
    let usage = Usage {
        calls: 1,
        input,
        output: answer + thoughts,
        reasoning: thoughts,
        ..Usage::default()
    };
    let cost = priced(model, input, 0, answer - pictures + thoughts, pictures);
    (Some(usage), cost)
}

fn openai_bill(model: &str, u: &serde_json::Value) -> (Option<Usage>, Option<f64>) {
    if !u.is_object() {
        return (None, None);
    }
    let input = u["input_tokens"].as_u64().unwrap_or(0);
    let output = u["output_tokens"].as_u64().unwrap_or(0);
    let pictures = u["input_tokens_details"]["image_tokens"]
        .as_u64()
        .unwrap_or(0)
        .min(input);
    let usage = Usage {
        calls: 1,
        input,
        output,
        ..Usage::default()
    };
    (
        Some(usage),
        priced(model, input - pictures, pictures, 0, output),
    )
}

/// Output tokens and USD one picture is expected to take. OpenAI's table prices square 1K
/// pictures; larger ones are taken to grow with their pixels.
pub fn expected(opts: &ImageOpts, model: &str, text_tokens: u64) -> (u64, Option<f64>) {
    let tokens = match opts.engine {
        ImageEngine::Pollinations => return (0, Some(0.0)),
        ImageEngine::Gemini => match (model, opts.size) {
            ("gemini-3-pro-image", ImageSize::K4) => 2_000,
            ("gemini-3-pro-image", _) => 1_120,
            (_, ImageSize::K1) => 1_120,
            (_, ImageSize::K2) => 1_680,
            (_, ImageSize::K4) => 3_780,
        },
        ImageEngine::OpenAi => {
            let square = match opts.quality {
                ImageQuality::Low => 823.0,
                ImageQuality::Medium => 1_450.0,
                ImageQuality::High => 1_757.0,
            };
            let (w, h) = openai_pixels(opts.aspect, opts.size).unwrap_or((1_024, 1_024));
            let area = f64::from(w) * f64::from(h) / (1_024.0 * 1_024.0);
            (square
                * if opts.size == ImageSize::K1 {
                    1.0
                } else {
                    area
                })
            .round() as u64
        }
    };
    (tokens, priced(model, text_tokens, 0, 0, tokens))
}

/// Whether a context block only says where a picture or sound was saved: the path is no
/// part of what the picture shows or the voice reads, and it names this PC's user.
pub fn is_saved_note(text: &str) -> bool {
    let text = text.trim();
    text.starts_with('[')
        && !text.contains('\n')
        && [crate::media::media_dir(), crate::media::passing_dir()]
            .iter()
            .any(|dir| text.contains(&dir.display().to_string()))
}

impl crate::node::PromptNode {
    /// The pictures an image node's request carries, the one it changes first. The free
    /// service takes none.
    pub(crate) fn picture_references(&self, nodes: &[crate::node::PromptNode]) -> Vec<String> {
        if self.image.engine == ImageEngine::Pollinations {
            return Vec::new();
        }
        let own = self.image_path.iter().filter(|_| self.image.refine);
        let linked = self
            .inputs
            .iter()
            .filter(|_| self.image.references)
            .filter_map(|id| nodes.iter().find(|n| n.id == *id))
            .filter(|src| self.delivers(src))
            .filter_map(|src| src.image_path.as_ref());
        let mut out: Vec<String> = Vec::new();
        for p in own.chain(linked) {
            if !crate::media::is_network_path(p) && !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    /// The provider whose key an image or audio node uses, if any.
    pub fn media_provider(&self) -> Option<crate::store::Provider> {
        match self.mode {
            crate::node::NodeMode::Image => self.image.engine.provider(),
            crate::node::NodeMode::Audio => match self.tts_engine {
                speech::TtsEngine::Gemini => Some(crate::store::Provider::Gemini),
                speech::TtsEngine::Gnani => Some(crate::store::Provider::Gnani),
                // ElevenLabs has a key of its own, and is no provider of models.
                speech::TtsEngine::Windows | speech::TtsEngine::ElevenLabs => None,
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::fake::{Fake, Reply, TempDir};
    use serde_json::json;

    /// A tiny real PNG.
    fn png() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn b64() -> String {
        crate::llm::base64(&png())
    }

    fn job(engine: ImageEngine, base: &str, name: &str) -> PictureJob {
        let mut j = PictureJob::new(
            ImageOpts {
                engine,
                ..Default::default()
            },
            ImageConfig::default(),
            MediaAccess {
                gemini_endpoint: format!("{base}/v1beta/models/{{model}}:generateContent"),
                gemini_key: Some("GEMINI-K".into()),
                openai_endpoint: format!("{base}/v1/responses"),
                openai_key: Some("OPENAI-K".into()),
            },
        );
        j.text = "a red apple".into();
        j.stem = format!("pictest_{name}_{}", std::process::id());
        j.free_base = base.to_string();
        j
    }

    fn go(j: PictureJob) -> JobResult {
        j.run(Duration::from_secs(20), &|| false)
    }

    fn paid(r: JobResult) -> (String, Usage, f64, String) {
        match r {
            JobResult::Priced {
                text,
                usage,
                model,
                cost,
            } => (text, usage.unwrap(), cost.unwrap(), model),
            JobResult::Error(e) => panic!("{e:?}"),
            _ => panic!("not priced"),
        }
    }

    fn gemini_ok() -> serde_json::Value {
        json!({"candidates":[{"content":{"parts":[
                {"thought":true,"inlineData":{"mimeType":"image/png","data":"AAAA"}},
                {"text":"Here it is"},
                {"inlineData":{"mimeType":"image/png","data":b64()}},
                {"thought":true,"inlineData":{"mimeType":"image/png","data":"AAAA"}}]},"finishReason":"STOP"}],
            "usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":1130,
                "thoughtsTokenCount":200,
                "candidatesTokensDetails":[{"modality":"IMAGE","tokenCount":1120},
                                           {"modality":"TEXT","tokenCount":10}]}})
    }

    #[test]
    fn gemini_makes_a_priced_picture() {
        let fake = Fake::start(|_| Reply::json(200, gemini_ok()));
        let mut j = job(ImageEngine::Gemini, &fake.base, "gem");
        j.opts.aspect = Aspect::Wide;
        j.opts.size = ImageSize::K2;
        j.opts.transparent = true;
        let (path, usage, cost, model) = paid(go(j));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            crate::aimark::marked("png", png()),
            "not the thought image"
        );
        assert_eq!(model, "gemini-nano-banana-3");
        assert_eq!((usage.input, usage.output), (100, 1_330));
        // 100 in at $1.50, 210 text and thought at $7.50, 1,120 picture at $30 a million.
        assert!(
            (cost - (150.0 + 1_575.0 + 33_600.0) / 1e6).abs() < 1e-12,
            "{cost}"
        );
        let r = &fake.requests()[0];
        assert_eq!(
            r.path,
            "/v1beta/models/gemini-nano-banana-3:generateContent"
        );
        assert_eq!(r.header("x-goog-api-key"), Some("GEMINI-K"));
        let b = r.json();
        assert_eq!(b["store"], false);
        assert_eq!(
            b["generationConfig"]["imageConfig"],
            json!({"aspectRatio":"16:9","imageSize":"2K","background":"TRANSPARENT"})
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn openai_makes_and_changes_pictures() {
        let fake = Fake::start(|_| {
            Reply::json(
                200,
                json!({"data":[{"b64_json":b64()}],"usage":{"input_tokens":1000,
                    "input_tokens_details":{"text_tokens":200,"image_tokens":800},
                    "output_tokens":1450}}),
            )
        });
        let dir = TempDir::new("picref");
        let (path, _, cost, model) = paid(go(job(ImageEngine::OpenAi, &fake.base, "oa1")));
        assert_eq!(model, "gpt-image-2.6-flare");
        assert!(
            (cost - (1_000.0 + 6_400.0 + 43_500.0) / 1e6).abs() < 1e-12,
            "{cost}"
        );
        let _ = std::fs::remove_file(path);
        let mut j = job(ImageEngine::OpenAi, &fake.base, "oa2");
        j.references = vec![dir.file("a.png", &png())];
        let _ = std::fs::remove_file(paid(go(j)).0);
        // More than go along are said, not left out: nothing is asked for (12-27, D7).
        let mut many = job(ImageEngine::OpenAi, &fake.base, "oa3");
        many.references = vec![dir.file("a.png", &png()); 9];
        match go(many) {
            JobResult::Error(e) => {
                let said = e.display(crate::i18n::Lang::En);
                assert_eq!(said, "A node can send up to 8 images");
            }
            _ => panic!("a picture without the ninth"),
        }
        let r = fake.requests();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].path, "/v1/images/generations");
        assert_eq!(r[0].header("authorization"), Some("Bearer OPENAI-K"));
        assert_eq!(r[0].json()["size"], "auto");
        assert!(r[0].json().get("images").is_none());
        assert_eq!(r[1].path, "/v1/images/edits");
        let b = r[1].json();
        assert_eq!(b["store"], false);
        assert_eq!(
            b["images"][0]["image_url"],
            format!("data:image/png;base64,{}", b64())
        );
    }

    /// The free service's refusal carries a wait: it is waited out, in one job, and a second
    /// job does not start until the first is done.
    #[test]
    fn the_free_service_is_asked_again_after_the_wait_it_names() {
        let n = AtomicUsize::new(0);
        let fake = Fake::start(move |_| {
            if n.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::json(402, json!({"error":{"code":"FREE_LIMIT","message":"wait"}}))
                    .with("Retry-After", "1")
            } else {
                Reply::bytes(200, "image/png", png())
            }
        });
        let mut j = job(ImageEngine::Pollinations, &fake.base, "free");
        j.text = "가".repeat(600);
        j.opts.aspect = Aspect::Wide;
        let JobResult::Text(path) = go(j) else {
            panic!("no picture")
        };
        let _ = std::fs::remove_file(path);
        let r = fake.requests();
        assert_eq!(r.len(), 2);
        assert!(r[1].at - r[0].at >= Duration::from_millis(990));
        assert!(r[0].path.contains("width=768&height=432"), "{}", r[0].path);
        assert_eq!(r[0].path.matches("%EA%B0%80").count(), FREE_CHARS);
    }

    /// Two pictures in a row from the real free service: the second waits for its turn
    /// instead of failing. cargo test -- --ignored live_two_free_pictures
    #[test]
    #[ignore]
    fn live_two_free_pictures() {
        for n in 0..2 {
            let mut j = job(ImageEngine::Pollinations, FREE_BASE, "live");
            j.text = "a red apple on a wooden table".into();
            j.seed = 7 + n;
            j.opts.aspect = Aspect::Photo;
            let start = Instant::now();
            let JobResult::Text(path) = j.run(Duration::from_secs(240), &|| false) else {
                panic!("picture {n} failed")
            };
            let size = image::image_dimensions(&path).unwrap();
            println!("{n}: {:?} {size:?}", start.elapsed());
            let _ = std::fs::remove_file(path);
        }
    }

    /// Each job in the free service's line gets the time of the ones before it.
    #[test]
    fn the_free_line_gives_later_pictures_more_time() {
        let node = Duration::from_secs(60);
        let a = job(ImageEngine::Pollinations, "", "q1");
        let b = job(ImageEngine::Pollinations, "", "q2");
        assert!(b.limit(node) >= a.limit(node) + FREE_TURN);
        let paid = job(ImageEngine::Gemini, "", "q3");
        assert_eq!(paid.limit(node), Duration::from_secs(180));
    }

    /// A paid request that got through but whose answer was lost is not sent again.
    #[test]
    fn a_lost_answer_is_not_bought_twice() {
        let fake = Fake::start(|_| Reply::dropped());
        for engine in [ImageEngine::Gemini, ImageEngine::OpenAi] {
            match go(job(engine, &fake.base, "lost")) {
                JobResult::Error(e) => assert!(!e.is_retryable(), "{e:?}"),
                _ => panic!("made a picture from nothing"),
            }
        }
        assert_eq!(fake.requests().len(), 2);
        // One that never got there may be tried again.
        match go(job(ImageEngine::Gemini, "http://127.0.0.1:9", "refused")) {
            JobResult::Error(e) => assert!(e.is_retryable(), "{e:?}"),
            _ => panic!("made a picture from nothing"),
        }
    }

    #[test]
    fn a_refusal_says_why_and_keeps_its_bill() {
        let fake = Fake::start(|_| {
            Reply::json(
                200,
                json!({"candidates":[{"finishReason":"IMAGE_SAFETY"}],
                       "usageMetadata":{"promptTokenCount":100}}),
            )
        });
        match go(job(ImageEngine::Gemini, &fake.base, "no")) {
            JobResult::Error(JobError::SpentPriced(e, u, cost)) => {
                assert!(matches!(&*e, JobError::Refused(m) if m.contains("IMAGE_SAFETY")));
                assert_eq!(u.input, 100);
                assert!(cost.unwrap() > 0.0);
            }
            _ => panic!("no refusal"),
        }
    }

    #[test]
    fn no_key_sends_nothing() {
        let fake = Fake::start(|_| Reply::json(200, json!({})));
        for engine in [ImageEngine::Gemini, ImageEngine::OpenAi] {
            let mut j = job(engine, &fake.base, "nokey");
            j.access.gemini_key = None;
            j.access.openai_key = Some("  ".into());
            assert!(matches!(go(j), JobResult::Error(JobError::MissingKey)));
        }
        assert!(fake.requests().is_empty());
    }

    #[test]
    fn openai_sizes_keep_to_its_limits() {
        assert_eq!(openai_size(Aspect::Auto, ImageSize::K1), "auto");
        assert_eq!(openai_size(Aspect::Square, ImageSize::K1), "1024x1024");
        assert_eq!(openai_size(Aspect::Photo, ImageSize::K1), "1536x1024");
        assert_eq!(openai_size(Aspect::Wide, ImageSize::K4), "3840x2160");
        for a in Aspect::ALL {
            for s in ImageSize::ALL {
                let Some((w, h)) = openai_pixels(a, s) else {
                    continue;
                };
                let px = u64::from(w) * u64::from(h);
                assert!(
                    w % 16 == 0 && h % 16 == 0 && w.max(h) <= 3_840,
                    "{a:?} {s:?}"
                );
                assert!((655_360..=8_294_400).contains(&px), "{a:?} {s:?} {w}x{h}");
                if let Some((rw, rh)) = a.ratio() {
                    assert_eq!(w * rh, h * rw, "{a:?} {s:?}");
                }
            }
        }
    }

    /// The guess is what the price pages say one picture costs.
    #[test]
    fn expected_prices_match_the_price_pages() {
        let usd = |engine, size, quality, model: &str| {
            let o = ImageOpts {
                engine,
                size,
                quality,
                ..Default::default()
            };
            expected(&o, model, 0).1.unwrap()
        };
        use {ImageEngine::*, ImageQuality::*, ImageSize::*};
        for (got, want) in [
            (usd(Gemini, K1, Low, GEMINI_MODELS[0]), 0.0336),
            (usd(Gemini, K2, Low, GEMINI_MODELS[0]), 0.0504),
            (usd(Gemini, K4, Low, GEMINI_MODELS[0]), 0.1134),
            (usd(Gemini, K1, Low, "gemini-3-pro-image"), 0.1344),
            (usd(Gemini, K4, Low, "gemini-3-pro-image"), 0.24),
            (usd(OpenAi, K1, Low, OPENAI_MODELS[0]), 0.0247),
            (usd(OpenAi, K1, Medium, OPENAI_MODELS[0]), 0.0435),
            (usd(OpenAi, K1, High, OPENAI_MODELS[1]), 0.0527),
        ] {
            assert!((got - want).abs() < 0.0002, "{got} {want}");
        }
        let o = ImageOpts {
            engine: Gemini,
            ..Default::default()
        };
        assert_eq!(expected(&o, "some-new-model", 0).1, None);
    }

    /// A newer build's engine or shape reads as the default; the rest stays.
    #[test]
    fn unknown_choices_read_as_defaults() {
        let o: ImageOpts =
            serde_json::from_value(json!({"engine":"future","aspect":"16:9","size":"16K"}))
                .unwrap();
        assert_eq!(o.engine, ImageEngine::Pollinations);
        assert_eq!((o.aspect, o.size), (Aspect::Wide, ImageSize::K1));
        assert!(o.references);
    }
}
