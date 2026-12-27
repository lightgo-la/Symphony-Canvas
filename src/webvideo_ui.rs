//! Web videos on the screen: the picture, link and part of a video node, its look-up, and the
//! window a video plays in.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Id, Pos2, Rect, Sense, vec2};

use crate::i18n::{Lang, t};
use crate::node::{NodeMode, PromptNode};
use crate::nodeimage::NodeImage;
use crate::state::App;
use crate::store::Provider;
use crate::theme::{subtle, warn_ink};
use crate::videowatch::Eyes;
use crate::webvideo::{self, Asking, Gets, Info, Show, WebVideo};

/// How long after the last letter of a link its site is asked.
const TYPED_FOR: Duration = Duration::from_millis(700);
/// Height of the picture on the card at 100%, and of the rows under it.
const PICTURE_H: f32 = 150.0;
/// The most letters of a video's name a node takes for its own.
const TITLE_CHARS: usize = 40;

/// The videos of the canvas: which are being asked about, and which one plays.
#[derive(Default)]
pub(crate) struct Videos {
    /// Links typed: when to ask about each.
    due: HashMap<usize, Instant>,
    looking: HashMap<usize, Looking>,
    /// Why a link could not be read (the link, the reason).
    failed: HashMap<usize, (String, String)>,
    /// The node whose link box takes the keyboard next.
    pub(crate) focus: Option<usize>,
    /// The node whose transcript box takes it.
    pub(crate) script_focus: Option<usize>,
    pub(crate) playing: Option<Playing>,
    pub(crate) player: crate::player::Player,
    /// When it was last seen whether what the sites told has grown old.
    renewed: Option<Instant>,
}

/// Where YouTube's terms and Google's words on privacy are.
pub(crate) const YOUTUBE_TERMS: &str = "https://www.youtube.com/t/terms";
pub(crate) const GOOGLE_PRIVACY: &str = "https://policies.google.com/privacy";

/// The days since 1970.
fn today() -> u32 {
    (chrono::Utc::now().timestamp() / 86_400) as u32
}

struct Looking {
    url: String,
    rx: mpsc::Receiver<Result<(Info, Option<String>), String>>,
}

/// The video in the player's window.
pub(crate) struct Playing {
    pub node: usize,
    title: String,
    site: String,
    address: String,
    show: Show,
    /// YouTube's player: its terms are a press away.
    youtube: bool,
    /// Where the window leaves room for it (points), this frame.
    place: Option<Rect>,
}

/// What a person asked for on a card's video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Play,
    /// Its site is asked again.
    Look,
    /// A place to paste its transcript.
    Script,
    /// A prompt linked after it, to ask about it.
    Analyze,
}

/// What can help an AI with a video: Gemini's key, and a speech engine's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Aids {
    pub gemini: bool,
    pub ears: bool,
}

/// What the AI of `node` can take in a video with.
pub(crate) fn eyes(node: &PromptNode, cfg: &crate::store::AppConfig, aids: Aids) -> Eyes {
    let ai = node.provider.unwrap_or(cfg.provider);
    let model = node.effective_model(&cfg.model_for(ai));
    Eyes::new(ai, &model, aids.gemini, aids.ears)
}

/// What the boxes of a video changed.
#[derive(Default)]
pub(crate) struct Edited {
    pub armed: bool,
    pub typed: bool,
}

/// A video's part of a card, or of the editor.
pub(crate) struct Panel<'a> {
    /// Where it is drawn: the same node can be on the card and in the editor.
    pub at: &'static str,
    pub scale: f32,
    pub lang: Lang,
    /// What the node's AI can do with a video.
    pub eyes: Eyes,
    pub videos: &'a mut Videos,
}

impl Panel<'_> {
    fn id(&self, what: &'static str, node: usize) -> Id {
        Id::unique((what, self.at, node))
    }

    /// The video's picture with its play button; without a link, what to do.
    pub fn picture(
        &mut self,
        ui: &mut egui::Ui,
        node: &PromptNode,
        image: Option<NodeImage>,
        width: f32,
    ) -> Option<Act> {
        let (z, lang) = (self.scale, self.lang);
        let link = webvideo::link_of(node);
        let size = vec2(width, PICTURE_H * z);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let name = if node.video.title.is_empty() {
            t(lang, "영상 보기").to_string()
        } else {
            format!("{}: {}", t(lang, "영상 보기"), node.video.title)
        };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        let round = egui::CornerRadius::same((8.0 * z).clamp(0.0, 60.0) as u8);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, round, Color32::from_rgb(24, 24, 30));
        if let Some(NodeImage::Ready(tex)) = &image {
            // Fills the frame: what does not fit is cut off its sides.
            let own = tex.size_vec2().max(vec2(1.0, 1.0));
            let grown = own * (rect.width() / own.x).max(rect.height() / own.y);
            let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), rect.size() / grown);
            egui::Image::new(tex)
                .uv(uv)
                .corner_radius(round)
                .paint_at(ui, rect);
        }
        let font = egui::FontId::proportional((12.5 * z).max(1.0));
        let row = |text: &str, width: f32, color: Color32| {
            let mut job =
                egui::text::LayoutJob::simple_singleline(text.into(), font.clone(), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
            p.layout_job(job)
        };
        if link.is_none() {
            let text = t(lang, "영상 링크를 아래에 붙여 넣으세요");
            let light = Color32::from_rgb(214, 214, 224);
            let g = p.layout(text.to_string(), font.clone(), light, rect.width() * 0.8);
            p.galley(rect.center() - g.size() / 2.0, g, light);
            if resp.clicked() {
                self.videos.focus = Some(node.id);
            }
            return None;
        }
        // The play button.
        let r = 22.0 * z;
        let fill = if resp.hovered() {
            Color32::from_rgb(190, 18, 60)
        } else {
            Color32::from_black_alpha(176)
        };
        let c = rect.center();
        p.circle(
            c,
            r,
            fill,
            egui::Stroke::new(1.5 * z, Color32::from_white_alpha(200)),
        );
        let tri = [vec2(-0.32, -0.45), vec2(-0.32, 0.45), vec2(0.5, 0.0)];
        p.add(egui::Shape::convex_polygon(
            tri.iter().map(|v| c + *v * r).collect(),
            Color32::WHITE,
            egui::Stroke::NONE,
        ));
        // Its name and length, on a dark strip that reads over any picture.
        let words = if self.videos.asks(node.id) {
            t(lang, "영상 정보를 가져오는 중…").to_string()
        } else {
            let known = [node.video.title.as_str(), node.video.author.as_str()];
            let known: Vec<&str> = known.into_iter().filter(|s| !s.is_empty()).collect();
            if known.is_empty() {
                link.as_ref().map(|l| l.site_name()).unwrap_or_default()
            } else {
                known.join(" · ")
            }
        };
        let gap = 8.0 * z;
        let strip = Rect::from_min_max(
            Pos2::new(rect.left(), rect.bottom() - 26.0 * z),
            rect.right_bottom(),
        );
        let foot = egui::CornerRadius {
            sw: round.sw,
            se: round.se,
            ..egui::CornerRadius::ZERO
        };
        p.rect_filled(strip, foot, Color32::from_black_alpha(190));
        let mut right = strip.right() - gap;
        if let Some(s) = node.video.seconds {
            let g = row(&webvideo::clock_text(s), strip.width(), Color32::WHITE);
            right -= g.size().x;
            let y = strip.center().y - g.size().y / 2.0;
            p.galley(Pos2::new(right, y), g, Color32::WHITE);
            right -= gap;
        }
        let g = row(&words, right - strip.left() - gap, Color32::WHITE);
        let y = strip.center().y - g.size().y / 2.0;
        p.galley(Pos2::new(strip.left() + gap, y), g, Color32::WHITE);
        let clicked = resp.clicked();
        resp.on_hover_text(if words.is_empty() { name } else { words });
        clicked.then_some(Act::Play)
    }

    /// The box its link goes in.
    pub fn link(&mut self, ui: &mut egui::Ui, node: &mut PromptNode, width: f32) -> Edited {
        let mut out = Edited::default();
        // A link the prompt names is used while the box is empty.
        let named = webvideo::link_of(node).filter(|_| node.video.url.trim().is_empty());
        let hint = match &named {
            Some(l) => l.address(),
            None => t(self.lang, "영상 링크 붙여넣기 (유튜브·비메오·TED·mp4…)").to_string(),
        };
        let id = self.id("video-link", node.id);
        let before = webvideo::link(&node.video.url);
        let field = ui.add(
            egui::TextEdit::singleline(&mut node.video.url)
                .id(id)
                .hint_text(hint)
                .desired_width(width),
        );
        if self.videos.focus == Some(node.id) && self.at == "card" {
            self.videos.focus = None;
            field.request_focus();
        }
        out.armed = field.gained_focus();
        if field.changed() {
            out.typed = true;
            let now = webvideo::link(&node.video.url);
            let was_at = before.as_ref().and_then(|l| l.at);
            let same = before
                .zip(now.as_ref())
                .is_some_and(|(a, b)| a.same_video(b));
            // What was said about the last link is not said of this one. The same video by
            // another address keeps it, with the transcript pasted for it (12-27, C5).
            if !same {
                node.video.forget();
                if node.image_path.as_deref().is_some_and(webvideo::is_picture) {
                    node.image_path = None;
                }
            }
            self.videos.failed.remove(&node.id);
            match now {
                Some(l) => {
                    if !same || l.at != was_at {
                        node.video.start = l.at;
                    }
                    self.videos.due.insert(node.id, Instant::now() + TYPED_FOR);
                }
                None => {
                    self.videos.due.remove(&node.id);
                }
            }
        }
        out
    }

    /// How the node's AI gets at it, what to do when it cannot, and a prompt to ask about it.
    pub fn reader(&mut self, ui: &mut egui::Ui, node: &PromptNode) -> Option<Act> {
        let lang = self.lang;
        let mut act = None;
        ui.horizontal(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let link = webvideo::link_of(node);
            let barred = webvideo::gets(node, &self.eyes) == Some(Gets::Barred);
            if link.is_some() && !barred {
                // First in the row, so that a long line beside it gives way.
                let ask = ui.small_button(t(lang, "+ 분석")).on_hover_text(t(
                    lang,
                    "이 영상에 대해 묻는 프롬프트 노드를 이어 붙입니다. 여러 개를 붙여 서로 다른 AI와 질문을 쓸 수 있습니다",
                ));
                if ask.clicked() {
                    act = Some(Act::Analyze);
                }
            }
            let failed = self.videos.failed.get(&node.id);
            let failed =
                failed.filter(|(url, _)| link.as_ref().is_some_and(|l| l.address() == *url));
            // A pasted transcript is read whatever its site says.
            let failed = failed.filter(|_| node.video.script.trim().is_empty());
            if let Some((_, why)) = failed {
                if ui.small_button(t(lang, "다시 시도")).clicked() {
                    act = Some(Act::Look);
                }
                let said = t(lang, "영상 정보를 읽지 못했습니다: {why}").replace("{why}", why);
                ui.label(egui::RichText::new(&said).color(warn_ink(ui)))
                    .on_hover_text(&said);
                return;
            }
            let hears = self.eyes.hears || !node.video.script.trim().is_empty();
            let says = match webvideo::gets(node, &self.eyes) {
                // The row keeps its place: the card does not grow with the link.
                None => " ".to_string(),
                Some(Gets::Video) => t(lang, "Gemini가 영상을 직접 보고 답합니다").to_string(),
                Some(Gets::Told(eye)) => {
                    t(lang, "{eye} 모델이 영상을 보고, {ai} 모델이 답합니다")
                        .replace("{eye}", eye.name())
                        .replace("{ai}", self.eyes.provider.short())
                }
                Some(Gets::Scenes) if hears => {
                    t(lang, "장면 그림과 말소리로 분석합니다").to_string()
                }
                Some(Gets::Scenes) => {
                    t(lang, "장면 그림으로 분석합니다 (말소리 제외)").to_string()
                }
                Some(Gets::Speech) => t(lang, "말소리를 받아 적어 분석합니다").to_string(),
                Some(Gets::Script) => t(lang, "붙여 넣은 대본으로 분석합니다").to_string(),
                Some(Gets::Words) => t(lang, "영상은 보지 않고 페이지 글만 읽습니다").to_string(),
                Some(Gets::Demo) => {
                    t(lang, "데모 답입니다. AI를 연결하면 영상을 분석합니다").to_string()
                }
                Some(Gets::Barred) => t(lang, webvideo::BARRED).to_string(),
                Some(gets @ (Gets::Nothing | Gets::NeedsScript)) => {
                    if ui.small_button(t(lang, "대본 넣기")).clicked() {
                        act = Some(Act::Script);
                    }
                    let says = match gets {
                        Gets::NeedsScript => t(lang, "대본이 있어야 분석합니다"),
                        _ => t(lang, "Gemini 키나 대본이 있어야 분석합니다"),
                    };
                    ui.label(egui::RichText::new(says).color(warn_ink(ui)))
                        .on_hover_text(says);
                    return;
                }
            };
            let label = ui.label(subtle(&says));
            if !says.trim().is_empty() {
                label.on_hover_text(says);
            }
        });
        act
    }

    /// Where the person pastes what is said in it.
    pub fn script(&mut self, ui: &mut egui::Ui, node: &mut PromptNode) -> Edited {
        let mut out = Edited::default();
        ui.label(subtle(t(self.lang, "대본")));
        let id = self.id("video-script", node.id);
        let hint = "가지고 있거나 써도 되는 대본을 붙여 넣으면 어떤 AI로도 분석합니다";
        let (field, _) =
            crate::nodeopts::long_text(ui, id, &mut node.video.script, t(self.lang, hint), 4);
        if self.videos.script_focus == Some(node.id) {
            self.videos.script_focus = None;
            field.request_focus();
            field.scroll_to_me(Some(egui::Align::Center));
        }
        out.armed = field.gained_focus();
        out.typed = field.changed();
        ui.label(subtle(t(
            self.lang,
            "권리가 있거나 허락받은 영상과 대본만 넣으세요.",
        )));
        out
    }

    /// The part of it that is looked at.
    pub fn part(&mut self, ui: &mut egui::Ui, node: &mut PromptNode) -> Edited {
        let lang = self.lang;
        let mut out = Edited::default();
        let (from, to) = (self.id("video-from", node.id), self.id("video-to", node.id));
        let width = 58.0 * self.scale;
        crate::inspector::prop_row(ui, t(lang, "볼 구간"), |ui| {
            let mut time = |ui: &mut egui::Ui, id: Id, at: &mut Option<u32>, hint: &str| {
                let kept = ui.data(|d| d.get_temp::<String>(id));
                let mut text =
                    kept.unwrap_or_else(|| at.map(webvideo::clock_text).unwrap_or_default());
                let read = webvideo::clock(&text);
                let mut edit = egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .hint_text(hint)
                    .desired_width(width);
                if read.is_none() && kept_text(ui, id) {
                    edit = edit.text_color(crate::theme::err_ink());
                }
                let field = ui.add(edit).on_hover_text(t(
                    lang,
                    "분:초로 적습니다 (예: 1:30). 비우면 처음부터 끝까지 봅니다",
                ));
                out.armed |= field.gained_focus();
                if field.changed() {
                    out.typed = true;
                    *at = webvideo::clock(&text).filter(|s| *s > 0);
                }
                // While it is typed in, the letters are the person's; then the time it is.
                if field.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, text));
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
            };
            time(ui, from, &mut node.video.start, t(lang, "처음"));
            ui.label("–");
            time(ui, to, &mut node.video.end, t(lang, "끝"));
        });
        out
    }
}

/// The name a node takes from its video's.
fn own_name(title: &str) -> String {
    title.chars().take(TITLE_CHARS).collect()
}

/// A time box holds letters that say something.
fn kept_text(ui: &egui::Ui, id: Id) -> bool {
    ui.data(|d| d.get_temp::<String>(id))
        .is_some_and(|text| !text.trim().is_empty())
}

impl Videos {
    /// Its site is being asked about it.
    pub(crate) fn asks(&self, node: usize) -> bool {
        self.looking.contains_key(&node)
    }
}

/// The prompt written beside a video, for the screen's language: a start to be edited.
fn analysis_prompt(lang: Lang) -> String {
    lang.instruction(
        "앞 노드의 영상 내용을 분석하세요. 거기에 없는 내용은 지어내지 말고, 알 수 없으면 '확인 필요'라고 쓰세요.\n\n## 핵심 요약\n## 주요 주장과 근거\n## 눈여겨볼 장면\n## 더 확인할 점\n\n- 핵심 요약은 3~5줄로 쓰세요.\n- 장면이나 말을 들 때는 시각을 [분:초]로 붙이세요.",
        "Analyze the video of the previous node from what it says. Do not make up anything that is not there; where it cannot tell, write 'to be confirmed'.\n\n## Summary\n## Main claims and their grounds\n## Scenes worth a look\n## To check further\n\n- Keep the summary to 3-5 lines.\n- Give the time of a scene or a statement as [minutes:seconds].",
        true,
    )
}

impl App {
    /// What can help the AI of a video node here, for the cards of a frame: not asked for a
    /// canvas without one.
    pub(crate) fn video_aids(&self) -> Aids {
        if !self.nodes.iter().any(|n| n.mode == NodeMode::WebVideo) {
            return Aids::default();
        }
        self.aids_for_video()
    }

    /// `video_aids` for a node that may be in another canvas: a sub-canvas's video was left
    /// out of the estimate (12-27, B4).
    pub(crate) fn aids_for_video(&self) -> Aids {
        Aids {
            gemini: self.provider_ready(Provider::Gemini),
            ears: self.video_ears().is_some(),
        }
    }

    pub(crate) fn eyes_of(&self, node: &PromptNode, aids: Aids) -> Eyes {
        eyes(node, &self.config, aids)
    }

    /// Links a prompt after a video, to ask about it: beside it, or under those there are.
    /// One step to undo.
    pub(crate) fn add_video_question(&mut self, video: usize) -> Option<usize> {
        let lang = self.config.lang;
        let film = self.nodes.iter().find(|n| n.id == video)?;
        let size = film.canvas_size(self.zoom);
        let mut pos = [film.pos[0] + size[0] + 60.0, film.pos[1]];
        let id = self.next_id;
        let title = t(lang, "영상 분석").to_string();
        self.add_prompt_node(title, analysis_prompt(lang));
        let own = self.nodes.iter().find(|n| n.id == id)?;
        let own = own.canvas_size(self.zoom);
        let taken: Vec<[f32; 4]> = self
            .nodes
            .iter()
            .filter(|n| n.id != id)
            .map(|n| {
                let [w, h] = n.canvas_size(self.zoom);
                [n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h]
            })
            .collect();
        // Down past every card that stands there.
        while let Some(at) = taken.iter().find(|r| {
            pos[0] < r[2] && r[0] < pos[0] + own[0] && pos[1] < r[3] && r[1] < pos[1] + own[1]
        }) {
            pos[1] = at[3] + 30.0;
        }
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.pos = pos;
            n.add_input(video);
            n.input_scope = crate::node::InputScope::Direct;
        }
        self.selected = [id].into_iter().collect();
        self.status = t(
            lang,
            "영상 분석 노드를 이어 붙였습니다. 질문을 고쳐 실행하면 영상부터 살펴봅니다.",
        )
        .to_string();
        self.reveal(pos);
        self.mark_dirty();
        Some(id)
    }

    /// The AI a video node made here gets: Gemini, the one that watches videos, when its key
    /// is there and the settings name another.
    pub(crate) fn video_ai(&self) -> Option<Provider> {
        let other = self.config.provider != Provider::Gemini;
        (other && self.provider_ready(Provider::Gemini)).then_some(Provider::Gemini)
    }

    /// Adds a node for a video of the web. With no link yet, its link box takes the keyboard.
    pub(crate) fn add_video_node(&mut self, url: &str, at: Option<[f32; 2]>) -> usize {
        let lang = self.config.lang;
        let id = self.next_id;
        let ai = self.video_ai();
        let url = url.trim();
        // It takes the one step to undo.
        self.add_prompt_node(t(lang, "웹 영상").to_string(), String::new());
        let mut pos = [0.0; 2];
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.mode = NodeMode::WebVideo;
            n.provider = ai;
            n.video = WebVideo {
                url: url.to_string(),
                start: webvideo::link(url).and_then(|l| l.at),
                ..WebVideo::default()
            };
            n.pos = at.unwrap_or(n.pos);
            pos = n.pos;
        }
        self.selected = [id].into_iter().collect();
        self.status = if url.is_empty() {
            self.videos.focus = Some(id);
            t(lang, "웹 영상 노드를 추가했습니다. 링크를 붙여 넣으세요.")
        } else {
            self.look_up_video(id);
            t(
                lang,
                "웹 영상 노드를 만들었습니다. ▶를 누르면 앱에서 보고, 실행하면 내용을 분석합니다.",
            )
        }
        .to_string();
        self.reveal(pos);
        self.mark_dirty();
        id
    }

    /// Asks the video's site about it, off this thread.
    pub(crate) fn look_up_video(&mut self, id: usize) {
        self.videos.due.remove(&id);
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let Some(link) = webvideo::link_of(node).filter(|_| node.mode == NodeMode::WebVideo) else {
            return;
        };
        let url = link.address();
        if self.videos.looking.get(&id).is_some_and(|l| l.url == url) {
            return;
        }
        self.videos.failed.remove(&id);
        let asking = Asking::of(&self.config);
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name(format!("video-{id}"))
            .spawn(move || {
                let told = webvideo::look_up(&link, &asking).map(|info| {
                    let picture = webvideo::keep_picture(&info, &asking);
                    (info, picture)
                });
                let _ = tx.send(told);
            });
        if started.is_ok() {
            self.videos.looking.insert(id, Looking { url, rx });
        }
    }

    /// What a site told of a video is not kept past its time: it is asked anew, or goes. A
    /// canvas from elsewhere, not trusted yet, asks nobody.
    pub(crate) fn renew_videos(&mut self, today: u32) {
        let mut ask = Vec::new();
        let mut gone = Vec::new();
        for node in &mut self.nodes {
            let told = node.mode == NodeMode::WebVideo
                && (!node.video.title.is_empty()
                    || node.image_path.as_deref().is_some_and(webvideo::is_picture))
                && webvideo::link_of(node).is_some_and(|l| l.told_by_site());
            if !told {
                continue;
            }
            // One from before this was written down: from now on.
            let since = *node.video.told_on.get_or_insert(today);
            if today.saturating_sub(since) <= webvideo::KEPT_DAYS {
                continue;
            }
            if self.untrusted {
                gone.push(node.id);
            } else {
                ask.push(node.id);
            }
        }
        for id in ask {
            self.look_up_video(id);
        }
        for id in gone {
            self.forget_told(id);
        }
    }

    fn forget_told(&mut self, id: usize) {
        let plain = t(self.config.lang, "웹 영상");
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        if !node.video.title.is_empty() && node.title == own_name(&node.video.title) {
            node.title = plain.to_string();
        }
        node.video.forget_told();
        let old = node.image_path.take_if(|p| webvideo::is_picture(p));
        self.drop_picture(old);
        self.touched.insert(id);
        self.mark_dirty();
    }

    /// Deletes a video's old picture, when no card shows it.
    fn drop_picture(&self, path: Option<String>) {
        if let Some(path) = path
            && !self
                .nodes
                .iter()
                .any(|n| n.image_path.as_ref() == Some(&path))
        {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Asks about links typed a moment ago, and takes in what the sites said.
    pub(crate) fn poll_videos(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let long_ago = |at: Instant| now.duration_since(at) > Duration::from_secs(60);
        if self.videos.renewed.is_none_or(long_ago) {
            // The folder is one for all tests of a run.
            if self.videos.renewed.is_none() && !cfg!(test) {
                let shown = self.nodes.iter().filter_map(|n| n.image_path.as_ref());
                let used = shown.map(std::path::PathBuf::from).collect();
                crate::aside::spawn("old-video-pictures", move || {
                    webvideo::sweep_pictures(&crate::media::media_dir(), &used);
                });
            }
            self.videos.renewed = Some(now);
            self.renew_videos(today());
        }
        let due: Vec<usize> = self
            .videos
            .due
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.look_up_video(id);
        }
        let mut told = Vec::new();
        self.videos.looking.retain(|id, l| {
            let got = match l.rx.try_recv() {
                Ok(got) => got,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Err("?".to_string()),
            };
            told.push((*id, std::mem::take(&mut l.url), got));
            false
        });
        for (id, url, got) in told {
            self.take_video_info(id, url, got);
        }
        if !self.videos.looking.is_empty() || !self.videos.due.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn take_video_info(
        &mut self,
        id: usize,
        url: String,
        got: Result<(Info, Option<String>), String>,
    ) {
        let lang = self.config.lang;
        let node = self.nodes.iter_mut().find(|n| {
            // Another link stands there by now.
            n.id == id
                && n.mode == NodeMode::WebVideo
                && webvideo::link_of(n).is_some_and(|l| l.address() == url)
        });
        let (Some(node), Ok((info, picture))) = (node, &got) else {
            match got {
                // A picture no card shows.
                Ok((_, Some(path))) => {
                    let _ = std::fs::remove_file(path);
                }
                Ok(_) => {}
                Err(why) => {
                    let why = crate::i18n::translated(lang, &why);
                    self.videos.failed.insert(id, (url.clone(), why));
                    let old = self.nodes.iter().any(|n| {
                        n.id == id
                            && n.video
                                .told_on
                                .is_some_and(|d| today().saturating_sub(d) > webvideo::KEPT_DAYS)
                            && webvideo::link_of(n).is_some_and(|l| l.address() == url)
                    });
                    if old {
                        self.forget_told(id);
                    }
                }
            }
            return;
        };
        // A node nobody named takes the video's name, and the new one with it.
        let named = node.title == t(lang, "웹 영상")
            || (!node.video.title.is_empty() && node.title == own_name(&node.video.title));
        let told = node.video.told_on.replace(today());
        let old = told.is_some_and(|d| today().saturating_sub(d) > webvideo::KEPT_DAYS);
        node.video.title.clone_from(&info.title);
        node.video.author.clone_from(&info.author);
        node.video.seconds = info.seconds;
        node.video.inside.clone_from(&info.inside);
        // A picture the person chose stays.
        let own = node.image_path.as_deref().is_none_or(webvideo::is_picture);
        let before = match old && own {
            true => node.image_path.take(),
            false => None,
        };
        match picture {
            Some(path) if own => node.image_path = Some(path.clone()),
            Some(path) => {
                let _ = std::fs::remove_file(path);
            }
            None => {}
        }
        if named && !info.title.is_empty() {
            node.title = own_name(&info.title);
        }
        self.drop_picture(before);
        self.touched.insert(id);
        self.mark_dirty();
    }

    /// What was pressed on a card's video.
    pub(crate) fn video_act(&mut self, id: usize, act: Act) {
        match act {
            Act::Play => self.play_video(id),
            Act::Look => self.look_up_video(id),
            Act::Script => {
                self.selected = [id].into_iter().collect();
                self.results_open = true;
                self.results_tab = crate::rightpage::RightPage::Node;
                self.insp_jump = Some("프롬프트");
                self.videos.script_focus = Some(id);
            }
            Act::Analyze => {
                self.add_video_question(id);
            }
        }
    }

    /// Plays a node's video: in the app where it can, else in the browser.
    pub(crate) fn play_video(&mut self, id: usize) {
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            return;
        };
        let Some(link) = webvideo::link_of(node) else {
            self.videos.focus = Some(id);
            return;
        };
        let unknown = node.video.title.is_empty() && !self.videos.asks(id);
        let mut video = node.video.clone();
        // Named in the prompt, its own start never came to the box.
        if video.url.trim().is_empty() {
            video.start = video.start.or(link.at);
        }
        video.url = link.url.to_string();
        let Some(show) = webvideo::show(&video).filter(|_| crate::player::IN_APP) else {
            self.open_video_outside(&link.address());
            return;
        };
        let title = if video.title.is_empty() {
            node.title.clone()
        } else {
            video.title.clone()
        };
        self.videos.playing = Some(Playing {
            node: id,
            title,
            site: link.site_name(),
            address: link.address(),
            show,
            youtube: webvideo::plays_youtube(&video),
            place: None,
        });
        if unknown {
            self.look_up_video(id);
        }
    }

    fn open_video_outside(&mut self, address: &str) {
        if !crate::gui::open_external(address) {
            self.status = t(self.config.lang, "브라우저를 열지 못했습니다.").to_string();
        }
    }

    /// The window a video plays in: the video's place, and what to do with it.
    pub(crate) fn render_player(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(playing) = &self.videos.playing else {
            return;
        };
        let (title, site) = (playing.title.clone(), playing.site.clone());
        let node = playing.node;
        let here = self.nodes.iter().any(|n| n.id == node);
        let running = self.pending.contains_key(&node);
        let youtube = playing.youtube;
        // Whoever plays YouTube's videos is bound by its terms: said, and agreed to, once.
        let asks = youtube && !self.config.video_terms;
        let playing = self.videos.player.is_open();
        let (mut open, mut outside, mut run, mut agreed) = (true, false, false, false);
        let mut read: Option<&str> = None;
        self.stage_modal_rect(ctx, "player-window");
        let place = crate::gui::Shell::new(
            "player-window",
            crate::gui::Icon::Play,
            &title,
            lang,
            self.config.theme,
        )
        .subtitle(&site)
        .size(640.0, 470.0)
        .min_size(340.0, 300.0)
        .show(ctx, &mut open, |ui| {
            let foot = ui.spacing().interact_size.y + 14.0;
            let size = vec2(
                ui.available_width(),
                (ui.available_height() - foot).max(200.0),
            );
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 0.0, Color32::BLACK);
            if asks {
                let inner = rect.shrink2(vec2(rect.width() * 0.1, 28.0));
                let mut ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(
                    egui::RichText::new(t(
                        lang,
                        "YouTube 영상은 YouTube 서비스 약관에 따라 재생합니다. 재생하면 YouTube와 Google이 시청 정보를 받습니다.",
                    ))
                    .color(Color32::from_gray(225)),
                );
                for (name, at) in [
                    (t(lang, "YouTube 약관"), YOUTUBE_TERMS),
                    (t(lang, "Google 개인정보처리방침"), GOOGLE_PRIVACY),
                ] {
                    let name = egui::RichText::new(name).color(Color32::from_rgb(130, 180, 255));
                    if ui.link(name).clicked() {
                        read = Some(at);
                    }
                }
                agreed = ui.button(t(lang, "동의하고 재생")).clicked();
            } else if !playing {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    t(lang, "재생기를 여는 중…"),
                    egui::FontId::proportional(13.0),
                    Color32::from_gray(170),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let can = here && !running;
                run = ui
                    .add_enabled(can, egui::Button::new(t(lang, "▶ 실행")))
                    .clicked();
                outside = ui.button(t(lang, "브라우저에서 열기")).clicked();
                if youtube && !asks {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    let terms = ui.link(subtle(t(lang, "YouTube 약관")));
                    if terms.on_hover_text(YOUTUBE_TERMS).clicked() {
                        read = Some(YOUTUBE_TERMS);
                    }
                }
            });
            rect
        });
        if let Some(playing) = &mut self.videos.playing {
            // Not started before that.
            playing.place = place.filter(|_| !asks);
        }
        if agreed {
            self.config.video_terms = true;
            self.mark_dirty();
        }
        if let Some(at) = read {
            self.open_video_outside(at);
        }
        if run {
            self.run_card(node);
        }
        if outside {
            let address = self.videos.playing.as_ref().map(|p| p.address.clone());
            self.open_video_outside(&address.unwrap_or_default());
            open = false;
        }
        if !open {
            self.videos.playing = None;
        }
    }

    /// Puts the video where its window left room for it. Last in the frame: it is a window of
    /// the system's over this one, and has to give way to what the app drew over that place.
    pub(crate) fn tend_player(&mut self, ctx: &egui::Context, window: Option<isize>) {
        let Some(playing) = &self.videos.playing else {
            self.videos.player.close();
            return;
        };
        // The one before it lay over the question, playing on (12-27, C2).
        if playing.youtube && !self.config.video_terms {
            self.videos.player.close();
            return;
        }
        let (Some(place), Some(window)) = (playing.place, window) else {
            return;
        };
        let px = ctx.pixels_per_point();
        let at = [
            (place.left() * px).round() as i32,
            (place.top() * px).round() as i32,
            (place.width() * px).round() as i32,
            (place.height() * px).round() as i32,
        ];
        let seen = !self.modal_open() && !covered(ctx, place);
        let (show, address) = (playing.show.clone(), playing.address.clone());
        if let Err(why) = self.videos.player.put(window, &show, at, seen) {
            self.videos.playing = None;
            self.open_video_outside(&address);
            self.status = t(
                self.config.lang,
                "앱 안에서 재생하지 못해 브라우저로 열었습니다: {why}",
            )
            .replace("{why}", &why);
            return;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.videos.player.give_back_keys();
        }
    }
}

/// Whether something of the app is drawn over the player's place: a window, a menu, a list.
/// A tip is not worth hiding a video for.
fn covered(ctx: &egui::Context, place: Rect) -> bool {
    let own = Id::unique("player-window");
    ctx.memory(|m| {
        m.layer_ids()
            .skip_while(|l| l.id != own)
            .skip(1)
            .filter(|l| l.order != egui::Order::Tooltip && m.areas().is_visible(l))
            .filter_map(|l| m.area_rect(l.id))
            .any(|r| r.intersect(place).is_positive())
    })
}
