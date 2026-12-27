//! A video for an AI that takes none: its scenes as pictures and what is said in it as text,
//! or the record another AI, which can watch it, writes of it.
//!
//! What is paid for on the way (a transcript, a record) goes on the node's own bill, and is
//! kept for a while: the next question about the same video, or the same node tried again,
//! does not pay for it twice.

use std::collections::VecDeque;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::filmsound::Found;
use crate::i18n::{Lang, t};
use crate::llm::{ImageInput, LlmClient, LlmRequest, Usage};
use crate::run::{JobError, JobResult};
use crate::speech::WavInfo;
use crate::store::Provider;
use crate::transcribe::SttJob;
use crate::webvideo::{Gemini, clock_text};

/// The most scenes an AI is shown, and one on this PC, whose window is small.
const SCENES: usize = 32;
const SCENES_HERE: usize = 8;
/// A video's sound goes to the speech engine in pieces of a minute at least, and in no more
/// pieces than this: the start of each is a time the answer can name.
const PIECE: f64 = 60.0;
const PIECES: f64 = 12.0;
/// How far from its place a cut is moved to fall between two words (seconds).
const AROUND: f64 = 3.0;
/// How long what was paid for is kept, and how much of it.
const KEPT_FOR: Duration = Duration::from_secs(3600);
const KEPT: usize = 8;

/// Tokens and USD of the calls on the way.
pub(crate) type Bill = (Usage, Option<f64>);

/// An AI asked on the way to the node's own.
#[derive(Clone)]
pub struct Helper {
    pub client: Arc<dyn LlmClient>,
    pub model: String,
}

/// Who can help with a video: each is there when its key is.
#[derive(Clone, Default)]
pub struct Help {
    /// Where Gemini is reached, for the files it is given.
    pub gemini_at: Gemini,
    /// Gemini, which watches videos.
    pub gemini: Option<Helper>,
    /// DeepSeek's model that takes pictures, for its others.
    pub flash: Option<Helper>,
    /// The speech engine that takes down what is said.
    pub ears: Option<SttJob>,
}

/// What there is to take in a video with, for one node's AI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Eyes {
    pub provider: Provider,
    /// Its model takes pictures.
    pub sees: bool,
    /// Gemini can watch it for it.
    pub gemini: bool,
    /// DeepSeek's model that takes pictures can look for it.
    pub flash: bool,
    /// What is said can be taken down.
    pub hears: bool,
    /// This PC can take a file apart, into its scenes and its sound: Windows does it. The
    /// card promised both where neither could be had (12-27, D4).
    pub films: bool,
}

impl Eyes {
    pub(crate) fn new(provider: Provider, model: &str, gemini: bool, hears: bool) -> Self {
        let sees = crate::llm::sees_images(provider, model);
        Self {
            provider,
            sees,
            gemini,
            flash: provider == Provider::DeepSeek && !sees,
            // An AI on this PC is chosen to keep things here: the sound of a file is sent to
            // no service for it.
            hears: hears && provider.bills(),
            films: cfg!(windows),
        }
    }

    pub(crate) fn scenes(&self) -> usize {
        if self.provider == Provider::Local {
            SCENES_HERE
        } else {
            SCENES
        }
    }
}

/// What was paid on the way.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Paid(pub Option<Bill>);

impl Paid {
    pub(crate) fn add(&mut self, bill: Option<Bill>) {
        self.0 = match (self.0, bill) {
            (Some(a), Some(b)) => Some(crate::subcanvas::both_bills(a, b)),
            (a, b) => a.or(b),
        };
    }

    /// `e` without what it was billed, which goes here. `model` is the one that was asked.
    fn take(&mut self, e: JobError, model: &str) -> JobError {
        let bill = match &e {
            JobError::SpentPriced(_, used, cost) => Some((*used, *cost)),
            e => e.billed().map(|used| priced(used, model)),
        };
        self.add(bill);
        match e {
            JobError::Spent(inner, _) | JobError::SpentPriced(inner, _, _) => *inner,
            e => e,
        }
    }

    /// `e` as the end of a job that had paid this before it.
    pub(crate) fn before(mut self, e: JobError, model: &str) -> JobError {
        if self.0.is_none() {
            return e;
        }
        let e = self.take(e, model);
        match self.0 {
            Some((used, cost)) => JobError::SpentPriced(Box::new(e), used, cost),
            None => e,
        }
    }

    /// The end of the job with this on its bill.
    pub(crate) fn on(mut self, out: JobResult) -> JobResult {
        if self.0.is_none() {
            return out;
        }
        match out {
            JobResult::Error(e) => JobResult::Error(self.before(e, "")),
            JobResult::Llm { text, usage, model } => {
                self.add(usage.map(|used| priced(used, &model)));
                let (usage, cost) = match self.0 {
                    Some((used, cost)) => (Some(used), cost),
                    None => (None, None),
                };
                JobResult::Priced {
                    text,
                    usage,
                    model,
                    cost,
                }
            }
            other => other,
        }
    }
}

fn priced(used: Usage, model: &str) -> Bill {
    let cost = crate::pricing::cost(model, &used, chrono::Utc::now());
    (used, cost)
}

// ── Kept for a while ───────────────────────────────────────────────

static STORE: Mutex<VecDeque<(String, Instant, String)>> = Mutex::new(VecDeque::new());

fn kept(key: &str) -> Option<String> {
    let store = STORE.lock().ok()?;
    let found = store
        .iter()
        .find(|(k, at, _)| k == key && at.elapsed() < KEPT_FOR)?;
    Some(found.2.clone())
}

fn keep(key: String, text: &str) {
    if let Ok(mut store) = STORE.lock() {
        store.retain(|(k, _, _)| *k != key);
        store.push_front((key, Instant::now(), text.to_string()));
        store.truncate(KEPT);
    }
}

/// Keeps the lines of the first `done` of a sound's `all` pieces: each was paid for, and the
/// next time goes on after them (12-27, D2).
fn keep_begun(key: &str, all: usize, done: usize, lines: &[String]) {
    if done > 0 {
        keep(
            format!("begun {all} {key}"),
            &format!("{done}\n{}", lines.join("\n")),
        );
    }
}

/// What `keep_begun` kept: how many pieces, and their lines.
fn begun(key: &str, all: usize) -> (usize, Vec<String>) {
    let text = kept(&format!("begun {all} {key}"));
    let parts = text.as_deref().and_then(|t| t.split_once('\n'));
    let found = parts.and_then(|(done, lines)| Some((done.parse().ok()?, lines)));
    found.map_or((0, Vec::new()), |(done, lines): (usize, &str)| {
        let lines = (!lines.is_empty()).then(|| lines.to_string());
        (done, lines.into_iter().collect())
    })
}

// ── What is said in it ─────────────────────────────────────────────

/// What was heard in a video. No words and no reason: nobody speaks in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Speech {
    pub words: String,
    /// What kept the rest of it from being taken down.
    pub why: Option<String>,
}

/// Where a sound of `total` seconds is cut: at whole minutes.
fn piece_seconds(total: f64) -> f64 {
    ((total / PIECES / PIECE).ceil() * PIECE).max(PIECE)
}

/// The byte ranges of a WAV's pieces, each cut moved to the quietest moment near it: a word
/// cut in two is heard in neither piece.
fn pieces(
    file: &mut (impl std::io::Read + std::io::Seek),
    info: &WavInfo,
) -> std::io::Result<Vec<(u64, u64)>> {
    let block = u64::from(info.block_align.max(1));
    let bytes = |seconds: f64| (seconds * f64::from(info.rate)) as u64 * block;
    let each = bytes(piece_seconds(info.seconds())).max(block);
    // One tenth of a second of samples at a time.
    let blink = bytes(0.1).max(block);
    let mut out = Vec::new();
    let (mut start, mut place) = (0, each);
    // What is left over at the end goes with the piece before it.
    while place + bytes(AROUND * 2.0) < info.data_len {
        let first = place.saturating_sub(bytes(AROUND)).max(start + block);
        let mut near = vec![0; (bytes(AROUND * 2.0)) as usize];
        file.seek(SeekFrom::Start(info.data_start + first))?;
        file.read_exact(&mut near)?;
        let loud = |part: &[u8]| -> u64 {
            let (samples, _) = part.as_chunks::<2>();
            samples
                .iter()
                .map(|s| u64::from(i16::from_le_bytes(*s).unsigned_abs()))
                .sum()
        };
        let quiet = near
            .chunks_exact(blink as usize)
            .enumerate()
            .min_by_key(|(_, part)| loud(part))
            .map_or(0, |(i, _)| i as u64);
        let half = blink / block / 2 * block;
        let cut = first + quiet * blink + half;
        out.push((info.data_start + start, cut - start));
        start = cut;
        place += each;
    }
    out.push((info.data_start + start, info.data_len - start));
    Ok(out)
}

/// Takes down what is said in the video at `film`, with a time at the start of each piece.
/// `name` is what the video is known by here.
pub(crate) fn speech(
    ears: &SttJob,
    (film, name): (&Path, &str),
    part: (Option<u32>, Option<u32>),
    going: &dyn Fn() -> bool,
    say: &dyn Fn(String),
    paid: &mut Paid,
) -> Result<Speech, JobError> {
    let key = format!("speech {:?} {name} {part:?}", ears.engine);
    if let Some(words) = kept(&key) {
        return Ok(Speech { words, why: None });
    }
    let lang = ears.lang;
    let (stop, hush) = (|| !going(), |_: String| {});
    let ctx = ears.ctx(&stop, &hush);
    say(format!("{}…", t(lang, "소리 꺼내는 중")));
    let sound = match crate::filmsound::heard(&ctx, film, part)? {
        Found::Silent => return Ok(Speech::default()),
        Found::Sound(sound) => sound,
        Found::Unread => {
            let why = t(lang, "이 PC에서 영상의 소리를 꺼내지 못했습니다").to_string();
            return Ok(Speech {
                words: String::new(),
                why: Some(why),
            });
        }
    };
    let failed = |e: String| JobError::Other(e);
    let info = crate::speech::wav_info_file(sound.path()).map_err(failed)?;
    let io = |e: std::io::Error| JobError::Other(e.to_string());
    let mut file = std::fs::File::open(sound.path()).map_err(io)?;
    let cut = pieces(&mut file, &info).map_err(io)?;
    let mut out = Speech::default();
    let (done, mut lines) = begun(&key, cut.len());
    for (i, &(start, len)) in cut.iter().enumerate().skip(done) {
        crate::retry::news();
        say(t(lang, "말소리를 받아 적는 중… {n}/{all}")
            .replace("{n}", &(i + 1).to_string())
            .replace("{all}", &cut.len().to_string()));
        // It goes with the sound's own folder.
        let piece = sound.path().with_file_name(format!("{}.wav", i + 1));
        let mut to = std::fs::File::create(&piece).map_err(io)?;
        to.write_all(&crate::speech::wav_header(&info, len))
            .map_err(io)?;
        file.seek(SeekFrom::Start(start)).map_err(io)?;
        std::io::copy(&mut (&mut file).take(len), &mut to).map_err(io)?;
        drop(to);
        let heard = ears.run(&[piece.display().to_string()], &stop, &hush);
        let _ = std::fs::remove_file(&piece);
        match heard {
            JobResult::Priced {
                text, usage, cost, ..
            } => {
                paid.add(usage.map(|used| (used, cost)));
                let a_second = f64::from(info.rate) * f64::from(info.block_align.max(1));
                let at = (start - info.data_start) as f64 / a_second;
                let at = part.0.unwrap_or(0) + at.round() as u32;
                lines.push(format!("[{}] {}", clock_text(at), text.trim()));
            }
            JobResult::Error(e) => match paid.take(e, "") {
                JobError::Cancelled => {
                    keep_begun(&key, cut.len(), i, &lines);
                    return Err(JobError::Cancelled);
                }
                JobError::Other(said) if said == crate::transcribe::NOTHING_SAID => {}
                e => {
                    keep_begun(&key, cut.len(), i, &lines);
                    out.why = Some(e.display(lang));
                    break;
                }
            },
            _ => {}
        }
    }
    out.words = lines.join("\n");
    if out.why.is_none() {
        keep(key, &out.words);
    }
    Ok(out)
}

// ── What is seen in it ─────────────────────────────────────────────

/// Puts the scenes into a request, each with its time said before it.
pub(crate) fn show(req: &mut LlmRequest, scenes: Vec<crate::filmframes::Scene>) {
    let made = scenes.into_iter().enumerate().map(|(i, s)| ImageInput {
        media_type: s.media_type.to_string(),
        data: crate::llm::base64(&s.picture),
        label: format!("Scene {} at {}:", i + 1, clock_text(s.at as u32)),
    });
    req.images.extend(made);
}

/// The scenes an AI is shown of a video of `seconds`.
pub(crate) fn scene_count(seconds: f64, most: usize) -> usize {
    crate::filmframes::moments(0.0, seconds, most).len()
}

// ── What another AI tells of it ────────────────────────────────────

/// What a video node with no question asks, and what an AI that watches for another is asked:
/// a text questions about the video can be answered from.
pub(crate) fn record_request(lang: Lang) -> String {
    lang.instruction(
        "이 영상의 기록을 쓰세요. 영상을 보지 못한 사람이 이 기록만 읽고도 영상에 관한 질문에 답할 수 있어야 합니다.\n\n## 세 줄 요약\n## 시각별 내용\n## 핵심 메시지\n\n- 시각별 내용은 [분:초]로 시작하는 줄로 쓰고, 장면이나 주제가 바뀔 때마다 줄을 나누세요.\n- 말한 내용, 보이는 사람·사물·동작·장소, 화면에 나온 글자와 숫자를 빠뜨리지 마세요.\n- 중요한 말은 들린 그대로 옮기세요.\n- 보이거나 들리지 않은 것은 지어내지 마세요.",
        "Write a record of this video. Someone who has not seen it must be able to answer questions about it from this record alone.\n\n## Summary in three lines\n## What happens, by time\n## Key message\n\n- Write what happens as lines that begin with [minutes:seconds], a new line whenever the scene or the subject changes.\n- Leave out nothing that is said, no person, object, action or place that is seen, and no text or number on the screen.\n- Give important statements word for word.\n- Do not make up anything that is not seen or heard.",
        true,
    )
}

/// What `helper` wrote of a video not long ago. `name` is what the video is known by here.
pub(crate) fn recall(helper: &Helper, name: &str) -> Option<String> {
    kept(&format!("record {} {name}", helper.model))
}

/// Has `helper` write its record of a video, and keeps it under `name`.
pub(crate) fn record(
    helper: &Helper,
    name: Option<&str>,
    ask: &LlmRequest,
    going: &dyn Fn() -> bool,
    paid: &mut Paid,
) -> Result<String, JobError> {
    let mut on = |_: &str| {
        crate::retry::news();
        going()
    };
    let client = helper.client.as_ref();
    let first = client.generate_stream(ask, &mut on);
    let out = crate::llm::ask_again(client, ask, first, |r| client.generate_stream(r, &mut on));
    match JobResult::from_llm(out, &helper.model) {
        JobResult::Llm { text, usage, model } => {
            paid.add(usage.map(|used| priced(used, &model)));
            if text.trim().is_empty() {
                return Err(JobError::NoAnswer(helper.model.clone(), None));
            }
            // Cut at its limit it was paid for all the same, and is cut again the next time.
            let text = match usage {
                Some(u) if u.cut > 0 => format!("{text}\n\n[…]"),
                _ => text,
            };
            if let Some(name) = name {
                keep(format!("record {} {name}", helper.model), &text);
            }
            Ok(text)
        }
        JobResult::Error(e) => Err(paid.take(e, &helper.model)),
        _ => Err(JobError::NoAnswer(helper.model.clone(), None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d02_the_pieces_taken_down_are_not_bought_again() {
        let key = "speech d02 https://a.test/a.mp4 (None, None)";
        assert_eq!(begun(key, 4), (0, vec![]));
        keep_begun(key, 4, 0, &[]);
        assert_eq!(begun(key, 4), (0, vec![]), "nothing was");
        // Nobody spoke in the first.
        keep_begun(key, 4, 1, &[]);
        assert_eq!(begun(key, 4), (1, vec![]));
        let lines = ["[1:00] 하나".to_string(), "[2:00] 둘".to_string()];
        keep_begun(key, 4, 3, &lines);
        assert_eq!(begun(key, 4), (3, vec![lines.join("\n")]));
        // Another part of it, cut otherwise.
        assert_eq!(begun(key, 5), (0, vec![]));
    }

    #[test]
    fn d02_a_cut_record_is_kept_too() {
        struct Short(std::sync::atomic::AtomicUsize);
        impl LlmClient for Short {
            fn name(&self) -> &str {
                "short"
            }
            fn generate_full(
                &self,
                _: &LlmRequest,
            ) -> Result<crate::llm::LlmOutput, crate::llm::LlmError> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let usage = Usage {
                    input: 10,
                    calls: 1,
                    cut: 1,
                    ..Usage::default()
                };
                Ok(crate::llm::LlmOutput {
                    text: "벌이 난다".into(),
                    usage: Some(usage),
                })
            }
        }
        let helper = Helper {
            client: Arc::new(Short(Default::default())),
            model: "d02-model".into(),
        };
        let name = "https://a.test/d02.mp4";
        let ask = LlmRequest::new("기록".into(), Vec::new(), helper.model.clone());
        let mut paid = Paid::default();
        let told = record(&helper, Some(name), &ask, &|| true, &mut paid).unwrap();
        assert!(told.ends_with("[…]"), "{told}");
        assert_eq!(recall(&helper, name), Some(told), "paid for: asked again?");
    }

    /// A tone of `seconds` at 1,000 samples a second, silent at the given seconds.
    fn sound(
        seconds: usize,
        silent: &[std::ops::Range<usize>],
    ) -> (WavInfo, std::io::Cursor<Vec<u8>>) {
        let info = WavInfo {
            format: 1,
            channels: 1,
            rate: 1_000,
            bits: 16,
            block_align: 2,
            data_start: 44,
            data_len: seconds as u64 * 2_000,
        };
        let mut bytes = crate::speech::wav_header(&info, info.data_len);
        for i in 0..seconds * 1_000 {
            let tone = if silent.iter().any(|s| s.contains(&i)) {
                0i16
            } else {
                9_000
            };
            bytes.extend(tone.to_le_bytes());
        }
        (info, std::io::Cursor::new(bytes))
    }

    /// A sound is cut at its minutes, each cut in the quiet moment near it; nothing is lost
    /// or heard twice.
    #[test]
    fn a_sound_is_cut_between_words() {
        assert_eq!(piece_seconds(20.0), 60.0);
        assert_eq!(piece_seconds(600.0), 60.0);
        assert_eq!(piece_seconds(3_600.0), 300.0);
        assert_eq!(piece_seconds(3_700.0), 360.0);
        let (info, mut file) = sound(150, &[61_500..61_900, 118_000..118_400]);
        let cut = pieces(&mut file, &info).unwrap();
        assert_eq!(cut.len(), 3);
        assert_eq!(cut[0].0, 44);
        assert!(cut.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
        assert_eq!(cut.iter().map(|c| c.1).sum::<u64>(), info.data_len);
        let at = |i: usize| (cut[i].0 - 44) / 2;
        assert!((61_500..61_900).contains(&at(1)), "{}", at(1));
        assert!((118_000..118_400).contains(&at(2)), "{}", at(2));
        // A little over a minute is one piece.
        let (info, mut file) = sound(65, &[]);
        assert_eq!(pieces(&mut file, &info).unwrap().len(), 1);
    }

    fn used(input: u64) -> Usage {
        Usage {
            calls: 1,
            input,
            ..Usage::default()
        }
    }

    /// What was paid on the way is on the bill of the answer, and of the failure.
    #[test]
    fn the_way_is_on_the_bill() {
        let mut paid = Paid::default();
        paid.add(Some((used(10), Some(0.5))));
        paid.add(Some((used(20), None)));
        let model = "claude-haiku-5-5";
        let answer = JobResult::Llm {
            text: "답".into(),
            usage: Some(used(1_000_000)),
            model: model.into(),
        };
        let JobResult::Priced { usage, cost, .. } = paid.on(answer) else {
            panic!("not priced");
        };
        let own = crate::pricing::cost(model, &used(1_000_000), chrono::Utc::now()).unwrap();
        assert_eq!((usage.unwrap().calls, usage.unwrap().input), (3, 1_000_030));
        assert!((cost.unwrap() - own - 0.5).abs() < 1e-9, "{cost:?}");
        let e = JobError::Spent(Box::new(JobError::Timeout), used(5));
        let JobError::SpentPriced(e, u, cost) = paid.before(e, model) else {
            panic!("not priced");
        };
        assert!(matches!(*e, JobError::Timeout));
        assert_eq!(u.input, 35);
        assert!(cost.unwrap() > 0.5);
        // Nothing paid on the way: the job's end is as it was.
        let e = Paid::default().before(JobError::Timeout, model);
        assert!(matches!(e, JobError::Timeout));
    }

    /// What was paid for is kept, the last few of them.
    #[test]
    fn a_record_is_kept_for_the_next_question() {
        for i in 0..KEPT {
            keep(format!("kept test {i}"), &i.to_string());
        }
        assert_eq!(kept("kept test 7").as_deref(), Some("7"));
        keep("kept test 7".into(), "new");
        assert_eq!(kept("kept test 7").as_deref(), Some("new"));
        assert_eq!(kept("kept test none"), None);
        assert!(STORE.lock().unwrap().len() <= KEPT);
    }
}
