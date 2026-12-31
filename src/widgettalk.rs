//! What a question of the desktop widget takes along (words copied elsewhere, pictures,
//! files, and what was said before it), the ready questions under its box, and the questions
//! kept for the next start.

use std::sync::Arc;

use eframe::egui;

use crate::attach::{Cut, file_name};
use crate::deskwidget::{End, Talk};
use crate::i18n::{Lang, t};
use crate::llm::{ContextBlock, ImageInput, LlmRequest, MAX_IMAGE_BYTES, MAX_IMAGES};
use crate::node::NodeMode;
use crate::phrases::{Pick, put};
use crate::state::App;
use crate::store::Provider;

/// Earlier questions that go along with one, and how much of each of them.
const PAST: usize = 6;
const PAST_ASK: usize = 2_000;
const PAST_ANSWER: usize = 6_000;
/// Asked this many seconds after the last one, a question starts anew.
const GOES_ON: i64 = 3_600;
/// The most things one question takes along, and the most of a copied text.
const MOST: usize = 10;
const MOST_COPIED: usize = 200_000;
/// The longer side of a picture as it is sent: the AIs make bigger ones smaller themselves.
const SIDE: usize = 2_000;
/// What a picture is reckoned at when a request is held to the budget (tokens).
const PICTURE: u64 = 1_600;

const BEFORE: &str = "earlier in this conversation";
const GOING_ON: &str = "The block [context:earlier in this conversation] holds what the \
    person asked and you answered before this message, which goes on from there.";

/// Something a question takes along.
#[derive(Debug)]
pub(crate) enum What {
    /// Words copied in another program, or (`answer`) an answer that is asked about.
    /// `searched`: that answer rests on what the web said.
    Text {
        text: String,
        answer: bool,
        searched: bool,
    },
    Picture(egui::ColorImage),
    File(String),
}

/// The same with what is drawn of it.
#[derive(Clone)]
pub(crate) struct Given {
    pub(crate) what: Arc<What>,
    pub(crate) thumb: Option<egui::TextureHandle>,
    /// It came with the key that opens the widget: what is copied next takes its place.
    /// With the conversation that went on before it.
    pub(crate) called: Option<u64>,
}

impl What {
    pub(crate) fn copied(text: &str) -> Self {
        Self::Text {
            text: text.trim().chars().take(MOST_COPIED).collect(),
            answer: false,
            searched: false,
        }
    }

    /// A picture no bigger than it is sent.
    pub(crate) fn picture(img: &egui::ColorImage) -> Self {
        let [w, h] = img.size;
        let long = w.max(h);
        if long <= SIDE {
            return Self::Picture(img.clone());
        }
        let fit = |side: usize| (side * SIDE / long).max(1);
        Self::Picture(smaller(img, [fit(w), fit(h)]))
    }

    /// What it is called in the window.
    pub(crate) fn name(&self, lang: Lang) -> String {
        match self {
            Self::Text { text, answer, .. } => {
                let key = if *answer {
                    "앞의 답 · {n}자"
                } else {
                    "복사한 글 · {n}자"
                };
                t(lang, key).replace("{n}", &text.chars().count().to_string())
            }
            Self::Picture(img) => t(lang, "그림 {w}×{h}")
                .replace("{w}", &img.size[0].to_string())
                .replace("{h}", &img.size[1].to_string()),
            Self::File(path) => file_name(path),
        }
    }

    /// What it holds, for the person to check before it is sent.
    pub(crate) fn peek(&self, lang: Lang) -> String {
        match self {
            Self::Text { text, .. } => {
                let (head, more) = crate::node::head(text, 600);
                if more {
                    format!("{head}…")
                } else {
                    head.to_string()
                }
            }
            Self::Picture(_) => self.name(lang),
            Self::File(path) => path.clone(),
        }
    }

    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            _ => std::ptr::eq(self, other),
        }
    }

    fn is_picture(&self) -> bool {
        match self {
            Self::Text { .. } => false,
            Self::Picture(_) => true,
            Self::File(path) => crate::attach::is_image(path),
        }
    }

    /// Tokens it takes that `estimate::rough_input` does not see.
    fn unseen_tokens(&self) -> u64 {
        match self {
            Self::Text { .. } => 0,
            _ if self.is_picture() => PICTURE,
            Self::Picture(_) => PICTURE,
            Self::File(path) => {
                let size = std::fs::metadata(path).map_or(0, |m| m.len());
                size.min(MOST_COPIED as u64) / 3
            }
        }
    }
}

/// `img` averaged down to `size`.
pub(crate) fn smaller(img: &egui::ColorImage, size: [usize; 2]) -> egui::ColorImage {
    let raw = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let [w, h] = img.size.map(|side| side as u32);
    let Some(whole) = image::RgbaImage::from_raw(w, h, raw) else {
        return img.clone();
    };
    let small = image::imageops::thumbnail(&whole, size[0] as u32, size[1] as u32);
    egui::ColorImage::from_rgba_premultiplied(size, small.as_raw())
}

/// `img` as it is sent. A PNG, or a JPEG when that is too big for the AIs (a photograph).
fn picture_input(img: &egui::ColorImage) -> Result<ImageInput, String> {
    let why = |e: image::ImageError| e.to_string();
    let [w, h] = img.size.map(|side| side as u32);
    let raw = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied());
    let whole = image::RgbaImage::from_raw(w, h, raw.collect()).ok_or("?")?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    let png = image::ImageFormat::Png;
    whole.write_to(&mut bytes, png).map_err(why)?;
    let mut media_type = "image/png";
    if bytes.get_ref().len() as u64 > MAX_IMAGE_BYTES {
        bytes = std::io::Cursor::new(Vec::new());
        let jpeg = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85);
        let flat = image::DynamicImage::ImageRgba8(whole).into_rgb8();
        flat.write_with_encoder(jpeg).map_err(why)?;
        media_type = "image/jpeg";
    }
    Ok(ImageInput {
        media_type: media_type.to_string(),
        data: crate::llm::base64(bytes.get_ref()),
        label: String::new(),
    })
}

/// On the worker thread: puts the pictures and files of `given` into `req`. Gives the files
/// that went only in part.
pub(crate) fn load_into(req: &mut LlmRequest, given: &[Arc<What>]) -> Result<Vec<Cut>, String> {
    let mut files = Vec::new();
    for what in given {
        match &**what {
            What::Text { .. } => {}
            What::Picture(img) => req.images.push(picture_input(img)?),
            What::File(path) => files.push(path.clone()),
        }
    }
    crate::attach::add_to(req, &files)
}

/// A question that is asked with one press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quick {
    Phrase(Pick),
    Translate,
}

/// The ones that have a button of their own, in this order.
pub(crate) const QUICK: [Quick; 4] = [
    Quick::Phrase(Pick::Ready(NodeMode::Summarize)),
    Quick::Translate,
    Quick::Phrase(Pick::Ready(NodeMode::Polish)),
    Quick::Phrase(Pick::Ready(NodeMode::Eli5)),
];

impl Quick {
    pub(crate) fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::Phrase(Pick::Ready(mode)) => t(lang, mode.label()),
            Self::Phrase(_) => "",
            Self::Translate => t(lang, "번역"),
        }
    }
}

/// What asks for a translation of `text`: into the person's language, and out of Korean
/// into English for one who reads Korean.
fn translate(lang: Lang, text: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphabetic());
    let (all, korean) = letters.fold((0, 0), |(all, korean), c| {
        let is_korean = matches!(c, '가'..='힣' | 'ㄱ'..='ㅣ');
        (all + 1, korean + usize::from(is_korean))
    });
    let mode = match lang {
        Lang::Ko if korean * 3 >= all && all > 0 => NodeMode::TranslateEn,
        Lang::Ko => NodeMode::TranslateKo,
        Lang::En => NodeMode::TranslateEn,
        _ => {
            return format!(
                "Translate the following text into natural {}. Output only the translation.",
                lang.english_name()
            );
        }
    };
    mode.system_preset_in(lang).unwrap_or_default()
}

/// The earlier talks as the AI reads them.
fn said(past: &[&Talk]) -> String {
    let part = |text: &str, most: usize| {
        let (head, more) = crate::node::head(text.trim(), most);
        format!("{head}{}", if more { "…" } else { "" })
    };
    let one = |talk: &&Talk| {
        format!(
            "Person: {}\nYou: {}",
            part(&talk.ask, PAST_ASK),
            part(&talk.answer, PAST_ANSWER)
        )
    };
    past.iter().map(one).collect::<Vec<_>>().join("\n\n")
}

/// Whether what `talk` holds may go to `to`: what an AI on this PC was asked and answered
/// stays on this PC.
fn may_go(talk: &Talk, to: Provider) -> bool {
    !(talk.provider == Provider::Local && to.bills())
}

// ── The questions kept ──────────────────────────────────────────────

/// Where they are kept: on this PC only, beside the save file.
pub(crate) fn talks_path() -> Option<std::path::PathBuf> {
    let store = crate::store::store_path()?;
    let stem = store.file_stem()?.to_string_lossy().to_string();
    Some(store.with_file_name(format!("{stem}-widget.json")))
}

/// Those of the last start. One this build cannot read is left out; a file that is no list
/// at all is put aside before the next save writes over it.
fn load_talks() -> Vec<Talk> {
    let Some(path) = talks_path() else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(all) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) else {
        if crate::store::quarantine(&path).is_some() {
            let _ = std::fs::remove_file(path);
        }
        return Vec::new();
    };
    let talks = all
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok());
    talks
        .map(|mut talk: Talk| {
            // The app ended before its answer came.
            if talk.end == End::Asked {
                talk.end = End::Stopped;
            }
            talk
        })
        .collect()
}

impl App {
    // ── What goes along ─────────────────────────────────────────────

    /// Puts `what` with the next question.
    pub(crate) fn give_widget(&mut self, what: What) {
        let lang = self.config.lang;
        if let What::File(path) = &what {
            if let Some(why) = crate::attach::unread(path) {
                self.widget.note = format!("{}: {}", file_name(path), t(lang, why));
                return;
            }
            let there = |g: &Given| matches!(&*g.what, What::File(p) if p == path);
            if self.widget.given.iter().any(there) {
                return;
            }
        }
        if self.widget.given.len() >= MOST {
            self.widget.note =
                t(lang, "첨부는 한 노드에 {n}개까지입니다.").replace("{n}", &MOST.to_string());
            return;
        }
        self.widget.note.clear();
        self.widget.given.push(Given {
            what: Arc::new(what),
            thumb: None,
            called: None,
        });
        self.widget.focus = 2;
    }

    /// The questions the next one goes on from, the first of them first.
    pub(crate) fn widget_past(&self) -> Vec<&Talk> {
        let to = self.widget_provider();
        let w = &self.widget;
        let now = chrono::Local::now().timestamp();
        let goes_on = |talk: &Talk| talk.thread == w.thread && now - talk.at < GOES_ON;
        if !w.talks.last().is_some_and(goes_on) {
            return Vec::new();
        }
        let told = |talk: &&Talk| {
            talk.thread == w.thread
                && matches!(talk.end, End::Told | End::Stopped)
                && !talk.answer.trim().is_empty()
                && may_go(talk, to)
        };
        let mut past: Vec<&Talk> = w.talks.iter().rev().filter(told).take(PAST).collect();
        past.reverse();
        past
    }

    /// What goes along with the next question came in part from the web: so does its answer
    /// then, and a card made of it says so (`outside_output`).
    pub(crate) fn widget_rests_on_web(&self, given: &[Arc<What>]) -> bool {
        let from_web = |what: &Arc<What>| matches!(**what, What::Text { searched: true, .. });
        given.iter().any(from_web) || self.widget_past().iter().any(|talk| talk.searched)
    }

    /// The next question goes on from nothing.
    pub(crate) fn new_widget_talk(&mut self) {
        self.widget.thread += 1;
    }

    /// `ask` with what goes along with it, and what the worker thread has yet to put in
    /// (`load_into`).
    pub(crate) fn widget_request(
        &self,
        ask: &str,
        given: &[Arc<What>],
    ) -> (LlmRequest, Vec<Arc<What>>) {
        let lang = self.config.lang;
        let past = self.widget_past();
        let old: Vec<&Arc<What>> = past.iter().flat_map(|talk| &talk.given).collect();
        let pictures = |all: &[&Arc<What>]| all.iter().filter(|g| g.is_picture()).count();
        let new: Vec<&Arc<What>> = given.iter().collect();
        let mut old_ones: Vec<&Arc<What>> = Vec::new();
        for what in old {
            // Asked about again, a thing goes once.
            if !new.iter().chain(&old_ones).any(|other| other.is(what)) {
                old_ones.push(what);
            }
        }
        let old = old_ones;
        // The AIs take so many pictures: the first of the talk give way to the new ones.
        let mut over = (pictures(&old) + pictures(&new)).saturating_sub(MAX_IMAGES);
        let old = old.into_iter().filter(|g| {
            let out = over > 0 && g.is_picture();
            over -= usize::from(out);
            !out
        });
        let old: Vec<&Arc<What>> = old.collect();
        let text = |what: &&Arc<What>| match &***what {
            What::Text { text, answer, .. } => {
                let source = if *answer {
                    "the answer asked about"
                } else {
                    "copied text"
                };
                Some(ContextBlock::new(source, text.as_str()))
            }
            _ => None,
        };
        let mut context: Vec<ContextBlock> = old.iter().filter_map(text).collect();
        // As a new prompt card with nothing set would ask it.
        let mut system = NodeMode::default()
            .system_preset_in(lang)
            .unwrap_or_default();
        if !past.is_empty() {
            context.push(ContextBlock::new(BEFORE, said(&past)));
            system = format!("{system}\n\n{GOING_ON}").trim().to_string();
        }
        context.extend(new.iter().filter_map(text));
        let model = self.config.model_for(self.widget_provider());
        let mut req =
            LlmRequest::new(ask.to_string(), context, model).with_options(None, None, system);
        req.lang = lang;
        self.hide_in(&mut req);
        let rest = old.into_iter().chain(new);
        let rest = rest.filter(|g| !matches!(***g, What::Text { .. }));
        (req, rest.cloned().collect())
    }

    /// Takes keys out of what is about to be sent: copied words hold one as often as typed
    /// ones, and the assistant hid them where the widget did not.
    fn hide_in(&self, req: &mut LlmRequest) {
        let secrets = self.assist_secrets();
        let texts = req.context.iter_mut().map(|block| &mut block.text);
        for text in texts.chain([&mut req.prompt]) {
            if let Some(hidden) = crate::assist::hide_keys(text, &secrets) {
                *text = hidden;
            }
        }
    }

    /// Tokens the things `load_into` puts in will take.
    pub(crate) fn widget_unseen(rest: &[Arc<What>]) -> u64 {
        rest.iter().map(|what| what.unseen_tokens()).sum()
    }

    /// Pictures are big: only those a next question may still need are kept.
    pub(crate) fn forget_old_given(&mut self) {
        let thread = self.widget.thread;
        let there = self.widget.talks.len();
        for (i, talk) in self.widget.talks.iter_mut().enumerate() {
            if talk.thread != thread || i + PAST < there {
                talk.given.retain(|g| !matches!(**g, What::Picture(_)));
            }
        }
    }

    // ── With one press ──────────────────────────────────────────────

    /// Asks a ready question about what is in the box or goes along; with nothing there,
    /// about the answer on show; with none of those it is put in the box, to be added to.
    pub(crate) fn quick_widget(&mut self, quick: Quick) {
        let lang = self.config.lang;
        if quick == Quick::Phrase(Pick::Keep) {
            let draft = self.widget.draft.clone();
            self.keep_preset(&crate::assist::one_line(&draft, 24), &draft);
            self.widget.note = self.status.clone();
            return;
        }
        let empty = self.widget.draft.trim().is_empty() && self.widget.given.is_empty();
        let to = self.widget_provider();
        let shown = self.widget_shown().filter(|_| empty);
        let shown = shown.filter(|talk| may_go(talk, to) && !talk.answer.trim().is_empty());
        let answer = shown.map(|talk| (talk.answer.trim().to_string(), talk.searched));
        let sentence = match quick {
            Quick::Translate => {
                let mut text = self.widget.draft.clone();
                text.extend(answer.iter().map(|(text, _)| text.as_str()));
                for g in &self.widget.given {
                    if let What::Text { text: copied, .. } = &*g.what {
                        text.push_str(copied);
                    }
                }
                translate(lang, &text)
            }
            Quick::Phrase(pick) => {
                let sentence = pick.sentence(lang, &self.config.presets);
                sentence.unwrap_or_default()
            }
        };
        self.widget.draft = put(&self.widget.draft, &sentence, lang);
        if let Some((text, searched)) = answer {
            // It is asked about that answer alone: what was before it says nothing here.
            self.new_widget_talk();
            self.give_widget(What::Text {
                text,
                answer: true,
                searched,
            });
        } else if empty {
            self.widget.focus = 3;
            self.widget.to_end = true;
            return;
        }
        self.run_widget();
    }

    // ── Kept for the next start ─────────────────────────────────────

    /// Reads those of the last start, once.
    pub(crate) fn load_widget_talks(&mut self) {
        if std::mem::replace(&mut self.widget.loaded, true) || !self.config.widget.keep {
            return;
        }
        self.widget.talks = load_talks();
        self.widget.shown = self.widget.talks.len().saturating_sub(1);
    }

    pub(crate) fn save_widget_talks(&mut self) {
        let Some(path) = talks_path().filter(|_| self.config.widget.keep) else {
            return;
        };
        let save = || -> Result<(), String> {
            let json = serde_json::to_vec(&self.widget.talks).map_err(|e| e.to_string())?;
            // Before the first save of the settings there is no folder.
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            crate::store::replace_file(&path, &json).map_err(|e| e.to_string())
        };
        if let Err(e) = save() {
            self.widget.note =
                t(self.config.lang, "대화를 저장하지 못했습니다: {e}").replace("{e}", &e);
        }
    }

    /// Whether they are kept from now on. Turned off, those on the disk go.
    pub(crate) fn keep_widget_talks(&mut self, on: bool) {
        self.config.widget.keep = on;
        self.mark_app_changed();
        if on {
            self.save_widget_talks();
        } else if let Some(path) = talks_path() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Clears them, here and on the disk. The one on its way stays.
    pub(crate) fn clear_widget_talks(&mut self) {
        self.widget.talks.retain(|talk| talk.end == End::Asked);
        self.widget.shown = 0;
        self.new_widget_talk();
        for talk in &mut self.widget.talks {
            talk.thread = self.widget.thread;
        }
        if self.widget.talks.is_empty() {
            if let Some(path) = talks_path() {
                let _ = std::fs::remove_file(path);
            }
        } else {
            self.save_widget_talks();
        }
    }
}
