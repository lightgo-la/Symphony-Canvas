//! Audio nodes read out by a voice that is paid for, in one voice or as a talk of two:
//! Gemini's speech models here, ElevenLabs' in `eleven`.

use crate::llm::Usage;
use crate::picture::{FINAL_CODES, gemini_refusal, gemini_url, key_of, paid_send_failed, spent};
use crate::run::JobError;
use crate::speech::{self, Pace, SpeechConfig, Try, TtsEngine};
use std::time::{Duration, Instant};

pub const MODELS: [&str; 2] = ["gemini-3.8-flash-lite-tts", "gemini-3.8-flash-tts"];

pub const VOICES: [&str; 30] = [
    "Kore",
    "Puck",
    "Zephyr",
    "Charon",
    "Fenrir",
    "Leda",
    "Orus",
    "Aoede",
    "Callirrhoe",
    "Autonoe",
    "Enceladus",
    "Iapetus",
    "Umbriel",
    "Algieba",
    "Despina",
    "Erinome",
    "Algenib",
    "Rasalgethi",
    "Laomedeia",
    "Achernar",
    "Alnilam",
    "Schedar",
    "Gacrux",
    "Pulcherrima",
    "Achird",
    "Zubenelgenubi",
    "Vindemiatrix",
    "Sadachbia",
    "Sadaltager",
    "Sulafat",
];

/// This PC's Gemini voice settings.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GeminiVoice {
    #[serde(default = "model")]
    pub model: String,
    /// The voice of a node that picks none.
    #[serde(default = "voice")]
    pub voice: String,
}

fn model() -> String {
    MODELS[0].to_string()
}

fn voice() -> String {
    VOICES[0].to_string()
}

impl Default for GeminiVoice {
    fn default() -> Self {
        Self {
            model: model(),
            voice: voice(),
        }
    }
}

/// An audio node's own choices for Gemini's voices.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VoiceOpts {
    /// Empty: the settings' voice.
    #[serde(default)]
    pub voice: String,
    /// How it is said ("calm, warm"). Empty: plain.
    #[serde(default)]
    pub style: String,
    /// The second speaker's voice: the text is then a talk of `name: words` lines.
    #[serde(default)]
    pub second: String,
}

impl VoiceOpts {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Characters one request reads: a few minutes. An answer ends at 16,384 tokens (some eleven
/// minutes), and slow Korean speech is about four characters a second.
pub const PIECE_CHARS: usize = 1_500;

/// How long one request of a paid voice may take.
pub fn piece_time(engine: TtsEngine, node: Duration) -> Duration {
    // ElevenLabs' models that act are slower than they speak well.
    let least = if engine == TtsEngine::ElevenLabs {
        300
    } else {
        180
    };
    node.max(Duration::from_secs(least))
}

/// How long the whole of `text` may take.
fn whole_time(engine: TtsEngine, text: &str, node: Duration) -> Duration {
    let piece = if engine == TtsEngine::ElevenLabs {
        crate::eleven::PIECE_CHARS
    } else {
        PIECE_CHARS
    };
    let n = text.chars().count().div_ceil(piece).max(1) as u32;
    // Pieces end at sentences, so there can be more of them than the length says.
    piece_time(engine, node).saturating_mul(n * 2)
}

/// A paid voice and the text it is to read.
pub enum Reader {
    Gemini(VoiceJob),
    ElevenLabs(crate::eleven::Reading),
}

impl Reader {
    /// The voice `node` picks. None: a free one, or Gnani's (`gnani::speak`).
    pub fn of(
        node: &crate::node::PromptNode,
        speech: &SpeechConfig,
        access: &crate::picture::MediaAccess,
        text: &str,
    ) -> Option<Reader> {
        let text = text.to_string();
        match node.tts_engine {
            TtsEngine::Gemini => Some(Reader::Gemini(VoiceJob {
                endpoint: access.gemini_endpoint.clone(),
                key: access.gemini_key.clone(),
                settings: speech.gemini_voice.clone(),
                opts: node.voice.clone(),
                text,
            })),
            TtsEngine::ElevenLabs => Some(Reader::ElevenLabs(crate::eleven::Reading {
                key: speech.eleven.key(),
                cfg: speech.eleven.clone(),
                opts: node.eleven.clone(),
                text,
            })),
            TtsEngine::Windows | TtsEngine::Gnani => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Reader::Gemini(_) => "Gemini",
            Reader::ElevenLabs(_) => "ElevenLabs",
        }
    }

    pub fn model(&self) -> &str {
        match self {
            Reader::Gemini(job) => job.settings.model.trim(),
            Reader::ElevenLabs(job) => job.cfg.model.trim(),
        }
    }

    /// How long one request and the whole text may take.
    pub fn times(&self, node: Duration) -> (Duration, Duration) {
        let (engine, text) = match self {
            Reader::Gemini(job) => (TtsEngine::Gemini, &job.text),
            Reader::ElevenLabs(job) => (TtsEngine::ElevenLabs, &job.text),
        };
        (piece_time(engine, node), whole_time(engine, text, node))
    }

    pub fn run(
        &self,
        node: Duration,
        stop: &dyn Fn() -> bool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Spoken, JobError> {
        let (each, limit) = self.times(node);
        match self {
            Reader::Gemini(job) => job.run(each, limit, stop, progress),
            Reader::ElevenLabs(job) => job.run(each, limit, stop, progress),
        }
    }
}

/// `e` after earlier pieces were `bought`: not a try the run repeats, which would buy them
/// again.
pub(crate) fn late(e: JobError, bought: bool) -> JobError {
    if bought && e.is_retryable() {
        JobError::Other(e.display(crate::i18n::Lang::Ko))
    } else {
        e
    }
}

/// Who says what.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub speaker: Option<String>,
    pub text: String,
}

/// The `name: words` lines of a talk of exactly two people. A line without a name goes on
/// with the one before.
pub(crate) fn talk(text: &str) -> Result<(Vec<Line>, [String; 2]), JobError> {
    let mut lines: Vec<Line> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for raw in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let named = raw.split_once([':', '：']).filter(|(name, words)| {
            let name = name.trim();
            name.chars().any(char::is_alphabetic)
                && name.chars().count() <= 20
                && !words.starts_with("//")
        });
        match (named, lines.last_mut()) {
            (Some((name, words)), _) => {
                let name = name.trim().trim_matches('*').to_string();
                if !names.contains(&name) {
                    names.push(name.clone());
                }
                lines.push(Line {
                    speaker: Some(name),
                    text: words.trim().trim_matches('*').trim().to_string(),
                });
            }
            (None, Some(last)) => {
                last.text.push('\n');
                last.text.push_str(raw);
            }
            (None, None) => return Err(not_two(0)),
        }
    }
    lines.retain(|l| !l.text.trim().is_empty());
    match <[String; 2]>::try_from(names) {
        Ok(names) => Ok((lines, names)),
        Err(names) => Err(not_two(names.len())),
    }
}

fn not_two(n: usize) -> JobError {
    JobError::Other(format!(
        "두 목소리로 읽으려면 글이 두 사람의 '이름: 말' 줄이어야 합니다 (찾은 이름 {n}개)"
    ))
}

/// The requests: lines together up to `most` characters, a longer line cut at its sentences.
pub(crate) fn pieces(lines: Vec<Line>, most: usize) -> Vec<Vec<Line>> {
    let mut out: Vec<Vec<Line>> = Vec::new();
    let mut held = 0;
    for line in lines {
        for text in crate::gnani::split_text(&line.text, most) {
            let n = text.chars().count();
            let part = Line {
                speaker: line.speaker.clone(),
                text,
            };
            match out.last_mut() {
                Some(last) if held + n <= most => {
                    held += n;
                    last.push(part);
                }
                _ => {
                    held = n;
                    out.push(vec![part]);
                }
            }
        }
    }
    out
}

fn body(
    piece: &[Line],
    voice: &str,
    style: &str,
    talk: Option<&[(String, String)]>,
) -> serde_json::Value {
    let parts: Vec<_> = piece
        .iter()
        .map(|l| {
            let mut meta = serde_json::Map::new();
            if let Some(s) = &l.speaker {
                meta.insert("speaker".into(), s.clone().into());
            }
            if !style.is_empty() {
                meta.insert("style".into(), style.into());
            }
            let mut part = serde_json::json!({"text": l.text});
            if !meta.is_empty() {
                part["speechMetadata"] = meta.into();
            }
            part
        })
        .collect();
    let named = |v: &str| serde_json::json!({"prebuiltVoiceConfig": {"voiceName": v}});
    let config = match talk {
        Some(two) => serde_json::json!({"multiSpeakerVoiceConfig": {"speakerVoiceConfigs":
            two.iter()
                .map(|(s, v)| serde_json::json!({"speaker": s, "voiceConfig": named(v)}))
                .collect::<Vec<_>>()}}),
        None => serde_json::json!({"voiceConfig": {"voice": voice}}),
    };
    serde_json::json!({
        "contents": [{"role": "user", "parts": parts}],
        "store": false,
        "generationConfig": {"responseModalities": ["AUDIO"], "speechConfig": config},
    })
}

/// What was read, and what it cost.
#[derive(Debug)]
pub struct Spoken {
    pub wav: Vec<u8>,
    pub usage: Option<Usage>,
    pub cost: Option<f64>,
}

pub struct VoiceJob {
    pub endpoint: String,
    pub key: Option<String>,
    pub settings: GeminiVoice,
    pub opts: VoiceOpts,
    pub text: String,
}

impl VoiceJob {
    fn run(
        &self,
        each: Duration,
        limit: Duration,
        stop: &dyn Fn() -> bool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Spoken, JobError> {
        let key = key_of(&self.key)?;
        let model = self.settings.model.trim();
        let url = gemini_url(&self.endpoint, model)?;
        let text = self.text.trim();
        if text.is_empty() {
            return Err(JobError::Other("읽을 글이 없습니다".to_string()));
        }
        if let Some(why) = crate::media::too_long_to_speak(text) {
            return Err(JobError::Other(why));
        }
        let pick = |v: &str| match v.trim() {
            "" => self.settings.voice.trim().to_string(),
            v => v.to_string(),
        };
        let voice = pick(&self.opts.voice);
        let (lines, two) = if self.opts.second.trim().is_empty() {
            let line = Line {
                speaker: None,
                text: text.to_string(),
            };
            (vec![line], None)
        } else {
            let (lines, [a, b]) = talk(text)?;
            let second = pick(&self.opts.second);
            (lines, Some([(a, voice.clone()), (b, second)]))
        };
        let pieces = pieces(lines, PIECE_CHARS);
        let client = crate::http::api_client(each).map_err(JobError::Network)?;
        let secrets = vec![key.to_string()];
        let t = Try {
            gate: None,
            pace: Pace::for_app(),
            deadline: Instant::now() + limit,
            stop,
            secrets: &secrets,
            final_codes: FINAL_CODES,
        };
        let mut wavs = Vec::with_capacity(pieces.len());
        let mut used: Option<Usage> = None;
        // The pieces before one that fails are paid for.
        let bill = |used: Option<Usage>| {
            (
                used,
                used.and_then(|u| crate::pricing::cost(model, &u, chrono::Utc::now())),
            )
        };
        let failed = |e: JobError, used: Option<Usage>| {
            let (u, cost) = bill(used);
            spent(e, u, cost)
        };
        for (i, piece) in pieces.iter().enumerate() {
            progress(i, pieces.len());
            let body = body(
                piece,
                &voice,
                self.opts.style.trim(),
                two.as_ref().map(|t| t.as_slice()),
            );
            let sent = speech::send_or(
                &t,
                &mut || Ok(client.post(&url).header("x-goog-api-key", key).json(&body)),
                &|e| paid_send_failed(e, &secrets),
            )
            .and_then(|held| {
                let text = held
                    .resp
                    .text()
                    .map_err(|e| paid_send_failed(e, &secrets))?;
                serde_json::from_str::<serde_json::Value>(&text)
                    .map_err(|e| JobError::Parse(e.to_string()))
            });
            let v = match sent {
                Ok(v) => v,
                Err(e) => return Err(failed(late(e, used.is_some()), used)),
            };
            let u = &v["usageMetadata"];
            if u.is_object() {
                used.get_or_insert_with(Usage::default).add(&Usage {
                    calls: 1,
                    input: u["promptTokenCount"].as_u64().unwrap_or(0),
                    output: u["candidatesTokenCount"].as_u64().unwrap_or(0),
                    ..Usage::default()
                });
            }
            let finish = v["candidates"][0]["finishReason"].as_str();
            if finish == Some("MAX_TOKENS") {
                let e = "소리가 출력 한도에서 끊겼습니다 — 글을 나누어 실행하세요";
                return Err(failed(JobError::Other(e.to_string()), used));
            }
            let wav = v["candidates"][0]["content"]["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|p| p["inlineData"]["data"].as_str())
                .and_then(crate::mcpwire::decode_base64);
            // Sound that came and a reason it stopped (`OTHER`): not the whole of it.
            let refused = gemini_refusal(&v);
            let Some(wav) = wav.filter(|w| !w.is_empty() && refused.is_none()) else {
                let why = refused.unwrap_or_else(|| "NO_AUDIO".to_string());
                let e = JobError::Refused(format!("소리를 만들지 않았습니다 ({why})"));
                return Err(failed(e, used));
            };
            wavs.push(wav);
        }
        progress(pieces.len(), pieces.len());
        let wav = speech::concat_wavs(&wavs).map_err(|e| failed(JobError::Parse(e), used))?;
        let (usage, cost) = bill(used);
        Ok(Spoken { wav, usage, cost })
    }
}

/// Audio tokens a text is expected to take: 25 a second, and about 0.3 seconds a text token.
pub fn expected_audio(text_tokens: u64) -> u64 {
    (text_tokens as f64 * 7.5).ceil() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::fake::{Fake, Reply, wav};
    use serde_json::json;

    fn job(base: &str, text: &str) -> VoiceJob {
        VoiceJob {
            endpoint: format!("{base}/v1beta/models/{{model}}:generateContent"),
            key: Some("GEMINI-K".into()),
            settings: GeminiVoice::default(),
            opts: VoiceOpts::default(),
            text: text.into(),
        }
    }

    fn said() -> serde_json::Value {
        json!({"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"audio/wav",
                "data":crate::llm::base64(&wav(24_000, 0.2))}}]},"finishReason":"STOP"}],
               "usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":250}})
    }

    fn go(j: &VoiceJob) -> Result<Spoken, JobError> {
        let each = Duration::from_secs(20);
        j.run(each, each * 9, &|| false, &|_, _| {})
    }

    #[test]
    fn a_long_text_is_read_in_pieces_and_joined() {
        let fake = Fake::start(|_| Reply::json(200, said()));
        let mut j = job(&fake.base, &"안녕하세요. ".repeat(500));
        j.opts.style = "차분하게".into();
        j.opts.voice = "Sulafat".into();
        let out = go(&j).unwrap();
        let sent = fake.requests();
        assert!(sent.len() >= 3, "{}", sent.len());
        let info = speech::wav_info_bytes(&out.wav).unwrap();
        assert!((info.seconds() - 0.2 * sent.len() as f64).abs() < 1e-6);
        let b = sent[0].json();
        let part = &b["contents"][0]["parts"][0];
        assert!(part["text"].as_str().unwrap().chars().count() <= PIECE_CHARS);
        assert_eq!(part["speechMetadata"], json!({"style": "차분하게"}));
        assert_eq!(
            b["generationConfig"]["speechConfig"]["voiceConfig"]["voice"],
            "Sulafat"
        );
        assert_eq!(b["store"], false);
        let u = out.usage.unwrap();
        assert_eq!(u.output, 250 * sent.len() as u64);
        let want = crate::pricing::cost(MODELS[0], &u, chrono::Utc::now());
        assert!(want.is_some_and(|c| c > 0.0) && out.cost == want);
    }

    #[test]
    fn a_made_voice_says_that_it_is_one() {
        let fake = Fake::start(|_| Reply::json(200, said()));
        let j = Reader::Gemini(job(&fake.base, "안녕하세요."));
        let stem = crate::media::unique_stem("audio_ai");
        let (each, going) = (Duration::from_secs(20), Default::default());
        let made = crate::run::make_paid_speech(&j, &stem, each, &going, &|_, _| {});
        let crate::run::JobResult::Priced { text, .. } = made else {
            panic!("no voice was made");
        };
        let file = std::fs::read(&text).unwrap();
        std::fs::remove_file(&text).unwrap();
        assert!(crate::aimark::tests::says("wav", &file));
        let long = speech::wav_info_bytes(&file).unwrap().seconds();
        assert!((long - 0.2).abs() < 1e-6, "{long}");
    }

    #[test]
    fn two_people_get_a_voice_each() {
        let fake = Fake::start(|_| Reply::json(200, said()));
        let mut j = job(
            &fake.base,
            "민수: 안녕!\n지영: 반가워.\n오늘 어때?\n민수: 좋아.",
        );
        j.opts.second = "Puck".into();
        go(&j).unwrap();
        let b = fake.requests()[0].json();
        let parts = b["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1]["text"], "반가워.\n오늘 어때?");
        assert_eq!(parts[1]["speechMetadata"]["speaker"], "지영");
        let two = &b["generationConfig"]["speechConfig"]["multiSpeakerVoiceConfig"]["speakerVoiceConfigs"];
        let voice = |i: usize| &two[i]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"];
        assert_eq!(
            (&two[0]["speaker"], voice(0)),
            (&json!("민수"), &json!("Kore"))
        );
        assert_eq!(
            (&two[1]["speaker"], voice(1)),
            (&json!("지영"), &json!("Puck"))
        );
        // One or three names is no talk of two: nothing is sent.
        for text in ["그냥 글입니다.", "A: 하나", "A: 1\nB: 2\nC: 3"] {
            j.text = text.into();
            assert!(go(&j).is_err(), "{text}");
        }
        assert_eq!(fake.requests().len(), 1);
    }

    /// A piece that fails after others were read: they stay billed, and the run does not
    /// buy them again.
    #[test]
    fn a_late_failure_keeps_the_bill_and_is_not_retried() {
        let n = std::sync::atomic::AtomicUsize::new(0);
        let fake = Fake::start(move |_| {
            if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                Reply::json(200, said())
            } else {
                Reply::json(503, json!({"error":{"message":"busy"}}))
            }
        });
        let e = go(&job(&fake.base, &"안녕하세요. ".repeat(500))).unwrap_err();
        assert!(!e.is_retryable(), "{e:?}");
        match e {
            JobError::SpentPriced(_, u, cost) => {
                assert_eq!(u.output, 250);
                assert!(cost.unwrap() > 0.0);
            }
            other => panic!("{other:?}"),
        }
        // Refused at once, nothing was bought: the run may try again.
        let busy = Fake::start(|_| Reply::json(503, json!({})));
        assert!(go(&job(&busy.base, "안녕")).unwrap_err().is_retryable());
    }

    #[test]
    fn a_cut_or_refused_answer_is_an_error() {
        // Cut: what was read so far came along, and it is not the whole text.
        let fake = Fake::start(|_| {
            let mut v = said();
            v["candidates"][0]["finishReason"] = "MAX_TOKENS".into();
            Reply::json(200, v)
        });
        assert!(go(&job(&fake.base, "안녕")).is_err());
        let fake =
            Fake::start(|_| Reply::json(200, json!({"candidates":[{"finishReason":"SAFETY"}]})));
        let e = go(&job(&fake.base, "안녕")).unwrap_err();
        assert!(
            matches!(&e, JobError::Refused(m) if m.contains("SAFETY")),
            "{e:?}"
        );
        let mut j = job("http://127.0.0.1:9", "안녕");
        j.key = None;
        assert!(matches!(go(&j), Err(JobError::MissingKey)));
    }
}
