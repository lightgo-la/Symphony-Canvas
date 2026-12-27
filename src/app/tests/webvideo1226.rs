//! 12-26: a node for a video of the web. It is looked at in the app, and asked about with a
//! prompt. One server stands for the video's site and for every AI; no test asks the real web.
use super::canvas_tables::{click_named, right_click};
use super::*;
use crate::commands::Cmd;
use crate::i18n::Lang;
use crate::node::{NodeMode, PromptNode};
use crate::player::told;
use crate::speech::fake::{Fake, Reply};
use crate::store::Provider;
use crate::webvideo_ui::Act;
use serde_json::json;

const TUBE: &str = "https://youtu.be/aqz-KE-bpKQ";
/// Two seconds with a tone, and two without a sound.
const REAL: &[u8] = include_bytes!("../../testdata/clip.mp4");
const SILENT: &[u8] = include_bytes!("../../testdata/silent.mp4");
const WORDS: &str = "이 강연은 벌이 사라지는 까닭을 세 가지로 나누어 설명합니다. ";

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_fn(64, 36, |x, y| {
        image::Rgba([(x * 4) as u8, (y * 7) as u8, 160, 255])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

/// A video file as far as its first bytes go.
fn mp4(size: usize) -> Vec<u8> {
    let mut file = b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom".to_vec();
    file.resize(size.max(24), 7);
    file
}

fn world() -> Fake {
    Fake::start(|r| {
        let base = format!("http://{}", r.header("host").unwrap_or_default());
        let html = |body: String| Reply::bytes(200, "text/html; charset=utf-8", body.into_bytes());
        let path = r.path.split('?').next().unwrap_or_default();
        match (r.method.as_str(), path) {
            ("GET", "/YouTube/oembed") if r.path.contains("gone0000000") => {
                Reply::bytes(404, "text/plain", b"Not Found".to_vec())
            }
            ("GET", "/YouTube/oembed") if r.path.contains("fail0000000") => {
                Reply::bytes(500, "text/plain", b"later".to_vec())
            }
            ("GET", "/YouTube/oembed") => Reply::json(
                200,
                json!({"title":"큰 토끼 이야기","author_name":"블렌더","thumbnail_url":format!("{base}/thumb.png")}),
            ),
            ("GET", "/Vimeo/oembed") => Reply::json(
                200,
                json!({"title":"바다","author_name":"촬영가","duration":125,"description":WORDS.repeat(8)}),
            ),
            ("GET", "/thumb.png") => Reply::bytes(200, "image/png", png()),
            ("GET", "/clip.mp4") => Reply::bytes(200, "video/mp4", mp4(5_000)),
            ("GET", "/big.mp4") => Reply::bytes(200, "video/mp4", mp4(15 * 1024 * 1024)),
            ("GET", "/real.mp4") => Reply::bytes(200, "video/mp4", REAL.to_vec()),
            ("GET", "/silent.mp4") => Reply::bytes(200, "video/mp4", SILENT.to_vec()),
            ("POST", "/v1/audio/transcriptions") if r.header("authorization") == Some("Bearer bad") => {
                Reply::json(400, json!({"error":{"message":"no such model"}}))
            }
            ("POST", "/v1/audio/transcriptions") => Reply::json(
                200,
                json!({"text":"벌이 사라집니다","usage":{"type":"duration","seconds":2.0}}),
            ),
            ("POST", "/chat/completions" | "/v1/chat/completions") => Reply::sse(&[
                &json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"벌 이야기입니다."}}]}).to_string(),
                &json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":700,"completion_tokens":9}}).to_string(),
                "[DONE]",
            ]),
            ("POST", "/v1/responses") => Reply::sse(&[
                &json!({"type":"response.output_text.delta","delta":"벌 이야기입니다."}).to_string(),
                &json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"벌 이야기입니다."}]}],"usage":{"input_tokens":700,"output_tokens":9}}}).to_string(),
            ]),
            ("POST", "/api/chat") => Reply::bytes(
                200,
                "application/x-ndjson",
                format!("{}\n", json!({"message":{"role":"assistant","content":"벌 이야기입니다."},"done":true,"done_reason":"stop","prompt_eval_count":700,"eval_count":9})).into_bytes(),
            ),
            ("GET", "/login.mp4") => html("<html><body>로그인하세요</body></html>".into()),
            ("GET", "/with-file") => html(format!(
                "<html><head><title>벌 이야기</title></head><body><p>{}</p><video src=\"/clip.mp4\"></video></body></html>",
                WORDS.repeat(8)
            )),
            ("GET", "/words") => html(format!(
                "<html><head><title>벌 이야기</title></head><body><p>{}</p></body></html>",
                WORDS.repeat(8)
            )),
            ("GET", "/bare") => html("<html><head><title>빈 곳</title></head><body>영상</body></html>".into()),
            ("POST", "/upload/v1beta/files") => {
                Reply::json(200, json!({})).with("x-goog-upload-url", &format!("{base}/put"))
            }
            ("POST" | "PUT", "/put") => Reply::json(
                200,
                json!({"file":{"name":"files/f","uri":format!("{base}/v1beta/files/f"),"state":"PROCESSING"}}),
            ),
            ("GET", "/v1beta/files/f") => {
                Reply::json(200, json!({"name":"files/f","state":"ACTIVE"}))
            }
            ("DELETE", "/v1beta/files/f") => Reply::json(200, json!({})),
            ("POST", p) if p.contains("enerateContent") => {
                let answer = json!({
                    "candidates":[{"content":{"parts":[{"text":"[0:30] 토끼가 나옵니다."}]},"finishReason":"STOP"}],
                    "usageMetadata":{"promptTokenCount":900,"candidatesTokenCount":12}});
                if p.contains(":stream") {
                    Reply::sse(&[&answer.to_string()])
                } else {
                    Reply::json(200, answer)
                }
            }
            ("POST", "/v1/messages") => Reply::sse(&[
                &json!({"type":"message_start","message":{"usage":{"input_tokens":9,"output_tokens":1}}}).to_string(),
                &json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}).to_string(),
                &json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"세 가지 까닭입니다."}}).to_string(),
                &json!({"type":"content_block_stop","index":0}).to_string(),
                &json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}).to_string(),
                &json!({"type":"message_stop"}).to_string(),
            ]),
            _ => Reply::json(404, json!({})),
        }
    })
}

pub(super) struct Desk {
    pub(super) app: App,
    pub(super) frame: eframe::Frame,
    pub(super) ctx: egui::Context,
    pub(super) web: Fake,
}

impl Drop for Desk {
    fn drop(&mut self) {
        crate::webvideo::STAND_IN.set(None);
        for n in &self.app.nodes {
            if let Some(p) = n
                .image_path
                .as_deref()
                .filter(|p| crate::webvideo::is_picture(p))
            {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

impl Desk {
    /// An app on Gemini, whose web is one server.
    pub(super) fn new() -> Self {
        let mut d = Self::unseen();
        d.idle();
        d
    }

    /// The same, before its first frame.
    pub(super) fn unseen() -> Self {
        let web = world();
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        no_network(&mut app);
        app.config.crawl_allow_private = true;
        app.config.video_terms = true;
        app.config.provider = Provider::Gemini;
        app.config.endpoint = format!("{}/v1beta/models/{{model}}:generateContent", web.base);
        app.config.model = "gemini-3.8-flash".into();
        app.session_key = "K".into();
        app.file_dialogs.set_parent(Some(1));
        crate::webvideo::STAND_IN.set(Some(web.base.clone()));
        crate::gui::opened_in_test();
        told::done();
        Self {
            app,
            frame,
            ctx,
            web,
        }
    }

    /// The same, on Claude.
    fn on_claude() -> Self {
        let mut d = Self::new();
        d.app.config.provider = Provider::Claude;
        d.app.config.endpoint = format!("{}/v1/messages", d.web.base);
        d.app.config.model = "claude-haiku-5-5".into();
        d
    }

    /// The same, with every AI on the server that stands for them, and only `keys` of theirs.
    pub(super) fn with_ais(keys: &[Provider]) -> Self {
        let mut d = Self::new();
        d.app.config.provider = Provider::Mock;
        d.app.session_key.clear();
        d.app.config.profiles.clear();
        for p in Provider::ALL {
            let path = match p {
                Provider::Mock => continue,
                Provider::Claude => "/v1/messages",
                Provider::Gemini => "/v1beta/models/{model}:generateContent",
                Provider::DeepSeek => "/chat/completions",
                Provider::Meta | Provider::Gnani => "/v1/chat/completions",
                Provider::Local => "/api/chat",
                Provider::OpenAi => "/v1/responses",
            };
            let key = if keys.contains(&p) { "K" } else { "" };
            d.app.config.profiles.push(crate::store::ProviderProfile {
                provider: p,
                endpoint: format!("{}{path}", d.web.base),
                model: p.default_model().to_string(),
                saved_key: key.to_string(),
            });
        }
        d
    }

    /// Until nothing runs any more.
    fn finish(&mut self) {
        let end = std::time::Instant::now() + Duration::from_secs(90);
        while self.app.batch.is_active() || !self.app.pending.is_empty() {
            assert!(std::time::Instant::now() < end, "it hangs");
            std::thread::sleep(Duration::from_millis(10));
            self.app.poll_jobs();
        }
    }

    /// Runs a node of `ai` on `url`; the node, and what was sent since to the AIs.
    pub(super) fn ask(
        &mut self,
        (ai, model): (Provider, &str),
        url: &str,
        prompt: &str,
    ) -> (PromptNode, Vec<crate::speech::fake::Req>) {
        let url = url.replace("{web}", &self.web.base);
        let id = self.app.add_video_node(&url, None);
        self.told(id);
        let before = self.web.requests().len();
        let n = self.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
        n.prompt = prompt.into();
        n.provider = Some(ai);
        n.model = Some(model.to_string()).filter(|m| !m.is_empty());
        run_node_to_end(&mut self.app, id);
        let sent = self.web.requests().split_off(before);
        let sent = sent.into_iter().filter(|r| r.method == "POST").collect();
        (self.node(id).clone(), sent)
    }

    pub(super) fn idle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    pub(super) fn press(&mut self, name: &str) {
        click_named(&mut self.app, &mut self.frame, &self.ctx, name);
        self.idle();
    }

    pub(super) fn shows(&mut self, part: &str) -> bool {
        let Desk {
            ctx, app, frame, ..
        } = self;
        !labels_containing(ctx, part, |ctx| App::update(app, ctx, frame)).is_empty()
    }

    /// Frames until no site is asked any more.
    pub(super) fn told(&mut self, id: usize) {
        self.answered(id);
        self.idle();
    }

    fn answered(&mut self, id: usize) {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while self.app.videos.asks(id) {
            assert!(std::time::Instant::now() < end, "the site never answered");
            std::thread::sleep(Duration::from_millis(10));
            self.app.poll_videos(&self.ctx);
        }
    }

    pub(super) fn node(&self, id: usize) -> &PromptNode {
        self.app.nodes.iter().find(|n| n.id == id).unwrap()
    }

    /// Runs a node on `url`; what Gemini was sent, if it was asked.
    fn run(&mut self, url: &str, prompt: &str) -> (usize, Option<serde_json::Value>) {
        let id = self.app.add_video_node(url, None);
        self.told(id);
        let n = self.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
        n.prompt = prompt.into();
        run_node_to_end(&mut self.app, id);
        let sent = self.web.requests();
        let asked = sent.iter().rfind(|r| r.path.contains("enerateContent"));
        (id, asked.map(|r| r.json()))
    }
}

/// The parts of a request to Gemini.
fn parts(sent: &serde_json::Value) -> Vec<serde_json::Value> {
    sent["contents"][0]["parts"].as_array().unwrap().clone()
}

/// The link's site is asked once: the card gets the video's name, maker and picture, and
/// where the link starts it. It is one step to undo.
#[test]
fn a_link_brings_its_name_and_its_picture() {
    let mut d = Desk::new();
    let steps = d.app.undo.len();
    let id = d.app.add_video_node(&format!("{TUBE}?t=1m5s"), None);
    d.told(id);
    let n = d.node(id);
    assert_eq!(n.mode, NodeMode::WebVideo);
    assert_eq!(n.title, "큰 토끼 이야기");
    assert_eq!(
        (n.video.title.as_str(), n.video.author.as_str()),
        ("큰 토끼 이야기", "블렌더")
    );
    assert_eq!(n.video.start, Some(65));
    let picture = std::path::PathBuf::from(n.image_path.as_deref().expect("a picture"));
    assert!(picture.is_file());
    assert_eq!(
        n.view(),
        crate::node::CardView::Prompt,
        "simple like any new card"
    );
    assert!(d.shows("Gemini가 영상을 직접 보고 답합니다"));
    let asked = d
        .web
        .paths()
        .iter()
        .filter(|p| p.contains("oembed"))
        .count();
    assert_eq!(asked, 1, "{:?}", d.web.paths());
    assert_eq!(d.app.undo.len(), steps + 1);
    d.app.undo();
    assert!(d.app.nodes.is_empty());
    let _ = std::fs::remove_file(picture);
}

/// A node somebody named keeps its name, and a picture of theirs stays.
#[test]
fn a_look_up_keeps_what_a_person_chose() {
    let mut d = Desk::new();
    let id = d.app.add_video_node("", None);
    assert_eq!(d.app.videos.focus, Some(id), "the link box is next");
    let n = &mut d.app.nodes[0];
    n.title = "내 자료".into();
    n.image_path = Some("C:/pictures/mine.png".into());
    n.video.url = TUBE.into();
    d.app.look_up_video(id);
    d.told(id);
    assert_eq!(d.node(id).title, "내 자료");
    assert_eq!(
        d.node(id).image_path.as_deref(),
        Some("C:/pictures/mine.png")
    );
    assert_eq!(d.node(id).video.title, "큰 토끼 이야기");
}

/// What a site says of a link that was changed meanwhile is not put on the new one.
#[test]
fn an_answer_about_the_last_link_is_dropped() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.app.nodes[0].video.url = "https://vimeo.com/76979871".into();
    d.told(id);
    assert_eq!(d.node(id).video.title, "");
    assert_eq!(d.node(id).image_path, None);
}

/// The link is typed in its box: its site is asked after a pause, a second link forgets the
/// first one's name, and an address nobody answers for says why, with a button to try again.
#[test]
fn a_typed_link_is_looked_up_and_a_dead_one_says_so() {
    let mut d = Desk::new();
    d.app.run_command(Cmd::Video, true);
    d.idle();
    let id = d.app.nodes[0].id;
    let type_in = |d: &mut Desk, text: &str| {
        run_frame(
            &mut d.app,
            &mut d.frame,
            &d.ctx,
            vec![egui::Event::Text(text.into())],
        );
    };
    type_in(&mut d, TUBE);
    assert_eq!(d.node(id).video.url, TUBE, "the box had the keyboard");
    assert!(!d.app.videos.asks(id), "not at every letter");
    std::thread::sleep(Duration::from_millis(800));
    d.idle();
    d.told(id);
    assert_eq!(d.node(id).video.title, "큰 토끼 이야기");
    let field = egui::Id::unique(("video-link", "card", id));
    d.ctx.memory_mut(|m| m.request_focus(field));
    run_frame(
        &mut d.app,
        &mut d.frame,
        &d.ctx,
        vec![key_event(egui::Key::A, true, egui::Modifiers::COMMAND)],
    );
    type_in(&mut d, "https://youtu.be/gone0000000");
    assert_eq!(d.node(id).video.title, "");
    assert_eq!(d.node(id).image_path, None);
    std::thread::sleep(Duration::from_millis(800));
    d.idle();
    d.told(id);
    assert!(d.shows("비공개이거나 없는 영상입니다"));
    d.press("다시 시도");
    d.told(id);
    let asked = d
        .web
        .paths()
        .iter()
        .filter(|p| p.contains("gone0000000"))
        .count();
    assert_eq!(asked, 2);
}

/// The canvas's menu, the node page and a pasted link make one; a link to an article is text
/// as before.
#[test]
fn it_is_added_from_the_menu_and_by_pasting_a_link() {
    let mut d = Desk::new();
    right_click(&mut d.app, &mut d.frame, &d.ctx, egui::pos2(700.0, 500.0));
    d.press("여기에 웹 영상 추가");
    assert_eq!(d.app.nodes.len(), 1);
    assert_eq!(d.app.nodes[0].mode, NodeMode::WebVideo);
    assert!(
        d.app
            .paste_text(&format!("  {TUBE}\n"), Some([900.0, 40.0]))
    );
    let n = d.app.nodes.last().unwrap();
    assert_eq!((n.mode, n.video.url.as_str()), (NodeMode::WebVideo, TUBE));
    assert_eq!(n.pos, [900.0, 40.0]);
    assert!(d.app.paste_text("https://example.com/news/1", None));
    assert_eq!(d.app.nodes.last().unwrap().mode, NodeMode::Normal);
    assert!(d.app.paste_text(&format!("이 영상 봐 {TUBE}"), None));
    assert_eq!(d.app.nodes.last().unwrap().mode, NodeMode::Normal);
}

/// Gemini gets the YouTube link itself, the part to look at, what is known about the video,
/// and the question.
#[test]
fn gemini_watches_a_youtube_link() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    let n = &mut d.app.nodes[0];
    (n.video.start, n.video.end) = (Some(30), Some(90));
    n.prompt = "누가 나오나요?".into();
    n.see_images = true;
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    let asked = sent
        .iter()
        .rfind(|r| r.path.contains("enerateContent"))
        .unwrap();
    let parts = parts(&asked.json());
    let video = parts
        .iter()
        .find(|p| p["fileData"].is_object())
        .expect("a video");
    let uri = video["fileData"]["fileUri"].as_str().unwrap();
    assert_eq!(uri, "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
    assert_eq!(
        video["videoMetadata"],
        json!({"startOffset":"30s","endOffset":"90s"})
    );
    let said = asked.json().to_string();
    for part in ["누가 나오나요?", "큰 토끼 이야기", "part: 0:30 - 1:30"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let n = d.node(id);
    assert_eq!(
        n.output, "[0:30] 토끼가 나옵니다.",
        "nothing added: it was watched"
    );
    // The card's own picture is not sent beside the video.
    assert!(!said.contains("image/png"), "{said}");
}

/// Without a question a record of it is asked for, not nothing.
#[test]
fn a_video_with_no_prompt_is_written_down() {
    let mut d = Desk::new();
    let (id, sent) = d.run(TUBE, "");
    assert!(
        sent.unwrap()
            .to_string()
            .contains("이 영상의 기록을 쓰세요")
    );
    assert_eq!(d.node(id).output, "[0:30] 토끼가 나옵니다.");
}

/// A small file goes in the request; a large one is uploaded, asked about, and taken away.
#[test]
fn a_video_file_goes_in_or_is_uploaded() {
    let made_since = |name: &str, began: i64| {
        let ms = name
            .strip_prefix("watch_")
            .and_then(|n| n.split('_').next());
        ms.and_then(|ms| ms.parse::<i64>().ok())
            .is_some_and(|ms| ms >= began)
    };
    let began = chrono::Utc::now().timestamp_millis();
    let mut d = Desk::new();
    let url = format!("{}/clip.mp4", d.web.base);
    let (id, sent) = d.run(&url, "무엇이 보이나요?");
    let video = parts(&sent.unwrap())
        .into_iter()
        .find(|p| p["inlineData"].is_object())
        .expect("a video");
    assert_eq!(video["inlineData"]["mimeType"], "video/mp4");
    assert_eq!(video["inlineData"]["data"], crate::llm::base64(&mp4(5_000)));
    assert!(!d.node(id).output.is_empty());
    assert!(!d.web.paths().iter().any(|p| p.contains("upload")));

    let url = format!("{}/big.mp4", d.web.base);
    let (id, sent) = d.run(&url, "무엇이 보이나요?");
    assert_eq!(d.node(id).output, "[0:30] 토끼가 나옵니다.");
    let video = parts(&sent.unwrap())
        .into_iter()
        .find(|p| p["fileData"].is_object())
        .expect("an uploaded video");
    let uri = video["fileData"]["fileUri"].as_str().unwrap();
    assert!(uri.ends_with("/v1beta/files/f"), "{uri}");
    let paths = d.web.paths();
    let at = |what: &str| paths.iter().rposition(|p| p.contains(what)).unwrap();
    assert!(at("/put") < at("enerateContent"));
    assert!(
        at("enerateContent") < at("DELETE /v1beta/files/f"),
        "{paths:?}"
    );
    // The folder is one for every copy of the app (and every test process): a file of
    // theirs goes too, one left behind does not.
    let mut left: Vec<_> = std::fs::read_dir(crate::media::passing_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| made_since(&e.file_name().to_string_lossy(), began))
        .map(|e| e.path())
        .collect();
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !left.is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        left.retain(|p| p.exists());
    }
    assert!(left.is_empty(), "{left:?}");
}

/// A page that answers for a file ("log in") is no video.
#[test]
fn a_page_in_place_of_the_file_is_refused() {
    let mut d = Desk::new();
    let url = format!("{}/login.mp4", d.web.base);
    let (id, sent) = d.run(&url, "무엇이 보이나요?");
    assert!(sent.is_none(), "nothing was sent: {sent:?}");
    let said = &d.node(id).output;
    assert!(said.contains("영상 정보를 읽지 못했습니다"), "{said}");
}

/// The video in a page is found and watched; a page with words only is read, and the answer
/// starts by saying so.
#[test]
fn a_page_is_watched_or_read() {
    const NOTE: &str = "※ 영상을 직접 보지 않고";
    let mut d = Desk::new();
    let url = format!("{}/with-file", d.web.base);
    let (id, sent) = d.run(&url, "요약");
    let sent = sent.unwrap();
    assert!(
        parts(&sent).iter().any(|p| p["inlineData"].is_object()),
        "{sent}"
    );
    assert!(!d.node(id).output.contains(NOTE));

    let url = format!("{}/words", d.web.base);
    let (id, sent) = d.run(&url, "요약");
    let sent = sent.unwrap().to_string();
    assert!(
        !sent.contains("inlineData") && sent.contains("벌이 사라지는 까닭"),
        "{sent}"
    );
    assert!(d.node(id).output.starts_with(NOTE), "{}", d.node(id).output);

    let before = d.web.requests().len();
    let url = format!("{}/bare", d.web.base);
    let (id, _) = d.run(&url, "요약");
    assert!(
        d.node(id).output.contains("읽을 글도 거의 없습니다"),
        "{}",
        d.node(id).output
    );
    let since = d.web.paths().split_off(before);
    assert!(
        !since.iter().any(|p| p.contains("enerateContent")),
        "{since:?}"
    );
}

/// A page's words any AI can read; the answer starts by saying that is all it read.
#[test]
fn another_ai_reads_a_pages_words() {
    let mut d = Desk::on_claude();
    let url = format!("{}/words", d.web.base);
    let id = d.app.add_video_node(&url, None);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.provider = Some(Provider::Claude);
    d.told(id);
    run_node_to_end(&mut d.app, id);
    let said = &d.node(id).output;
    assert!(
        said.starts_with("※") && said.ends_with("세 가지 까닭입니다."),
        "{said}"
    );
}

/// Pictures in a request, in whatever shape its AI takes them, and the times said before them.
#[cfg(windows)]
fn scenes_in(sent: &str) -> (usize, usize) {
    // A JPEG begins with these letters in base64.
    let pictures = sent.matches("/9j/").count() + sent.matches("iVBORw0KGgo").count();
    (pictures, sent.matches("Scene ").count())
}

/// A video file goes to every AI that takes pictures: its scenes, each after its time, and
/// what is said in it. What the speech engine takes is on the node's bill.
#[cfg(windows)]
#[test]
fn every_ai_that_sees_pictures_gets_a_files_scenes_and_words() {
    let ais = [
        (Provider::Claude, "claude-haiku-5-5", "/v1/messages"),
        (Provider::OpenAi, "gpt-6.3-astra", "/v1/responses"),
        (Provider::Meta, "muse-spark-1.3", "/v1/chat/completions"),
        (Provider::DeepSeek, "deepseek-flash", "/chat/completions"),
    ];
    for (ai, model, path) in ais {
        let mut d = Desk::with_ais(&[ai, Provider::OpenAi]);
        let (node, sent) = d.ask((ai, model), "{web}/real.mp4", "무엇이 나오나요?");
        assert!(
            !crate::node::is_failed_output(&node.output),
            "{ai:?}: {}",
            node.output
        );
        let asked: Vec<&str> = sent.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(asked, ["/v1/audio/transcriptions", path], "{ai:?}");
        let said = sent[1].json().to_string();
        assert_eq!(scenes_in(&said), (4, 4), "{ai:?}: {said}");
        for part in [
            "무엇이 나오나요?",
            "[0:00] 벌이 사라집니다",
            "Scene 1 at 0:00:",
        ] {
            assert!(said.contains(part), "{ai:?} {part}: {said}");
        }
        assert!(
            !node.output.contains('※'),
            "nothing was missed: {}",
            node.output
        );
        // Two calls, both on the bill: the hearing alone costs 2 / 60 of a minute.
        let used = node.last_usage.expect("usage");
        assert_eq!(used.calls, 2, "{ai:?}");
        if crate::pricing::cost(model, &used, chrono::Utc::now()).is_some() {
            assert!(
                node.last_cost.unwrap() > 2.0 / 60.0 * 0.004,
                "{ai:?}: {:?}",
                node.last_cost
            );
        }
    }
}

/// An AI on this PC sees fewer scenes, and the sound is sent to no service for it: the answer
/// starts by saying it was not heard.
#[cfg(windows)]
#[test]
fn an_ai_on_this_pc_sends_no_sound_out() {
    let mut d = Desk::with_ais(&[Provider::OpenAi]);
    let ai = (Provider::Local, "gemma4:e4b");
    let (node, sent) = d.ask(ai, "{web}/real.mp4", "무엇이 나오나요?");
    assert_eq!(sent.len(), 1, "{:?}", sent[0].path);
    let said = sent[0].json();
    let user = said["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(user["images"].as_array().unwrap().len(), 4);
    assert!(
        node.output.starts_with("※ 말소리는 듣지 못하고"),
        "{}",
        node.output
    );
    // One that reads text only has nothing to go by, and says what would help.
    let (node, sent) = d.ask((Provider::Local, "qwen3:8b"), "{web}/real.mp4", "무엇이?");
    assert!(sent.is_empty());
    assert!(
        node.output.contains("대본을 붙여 넣으세요"),
        "{}",
        node.output
    );
}

/// DeepSeek's larger model takes no pictures: Gemini watches for it, or, without a key of
/// Gemini's, DeepSeek's own that does. It answers from the record.
#[cfg(windows)]
#[test]
fn an_ai_that_reads_only_text_is_told_of_the_video() {
    const PRO: (Provider, &str) = (Provider::DeepSeek, "deepseek-v4-pro");
    let mut d = Desk::with_ais(&[Provider::DeepSeek, Provider::Gemini]);
    let (node, sent) = d.ask(PRO, "{web}/real.mp4", "무엇이 나오나요?");
    let asked: Vec<&str> = sent.iter().map(|r| r.path.as_str()).collect();
    assert!(
        asked[0].contains("enerateContent") && asked[1] == "/chat/completions",
        "{asked:?}"
    );
    let watched = sent[0].json().to_string();
    assert!(watched.contains("inlineData") && watched.contains("이 영상의 기록을 쓰세요"));
    assert!(
        !watched.contains("무엇이 나오나요?"),
        "the record is for any question"
    );
    let said = sent[1].json();
    assert_eq!(said["model"], "deepseek-v4-pro");
    let said = said.to_string();
    assert!(said.contains("[0:30] 토끼가 나옵니다.") && said.contains("무엇이 나오나요?"));
    assert_eq!(node.output, "벌 이야기입니다.");
    assert_eq!(node.last_usage.unwrap().calls, 2);

    let mut d = Desk::with_ais(&[Provider::DeepSeek]);
    let (node, sent) = d.ask(PRO, "{web}/real.mp4", "무엇이 나오나요?");
    let models: Vec<String> = sent.iter().map(|r| r.json()["model"].to_string()).collect();
    assert_eq!(models, ["\"deepseek-flash\"", "\"deepseek-v4-pro\""]);
    assert_eq!(scenes_in(&sent[0].json().to_string()), (4, 4));
    assert_eq!(scenes_in(&sent[1].json().to_string()), (0, 0));
    assert!(sent[1].json().to_string().contains("벌 이야기입니다."));
    // Nobody could hear it: no speech engine has a key.
    assert!(node.output.starts_with("※ 말소리는 듣지 못하고"));
    assert!(
        node.output.ends_with("\n\n벌 이야기입니다."),
        "{}",
        node.output
    );
}

/// A YouTube video: Gemini watches it, the node's AI answers. The next question about it, on
/// any AI, does not have it watched again. With no question the record is the answer, and no
/// other AI is asked.
#[test]
fn a_youtube_video_is_watched_once_for_every_ai() {
    let mut d = Desk::with_ais(&[Provider::Gemini, Provider::Claude, Provider::DeepSeek]);
    let claude = (Provider::Claude, "claude-haiku-5-5");
    let (node, sent) = d.ask(claude, TUBE, "누가 나오나요?");
    assert_eq!(sent.len(), 2);
    let video = parts(&sent[0].json());
    assert!(video.iter().any(|p| {
        p["fileData"]["fileUri"]
            .as_str()
            .is_some_and(|u| u.contains("aqz-KE-bpKQ"))
    }));
    assert!(
        sent[1]
            .json()
            .to_string()
            .contains("[0:30] 토끼가 나옵니다.")
    );
    assert_eq!(node.output, "세 가지 까닭입니다.");
    let used = node.last_usage.unwrap();
    assert_eq!((used.calls, used.output), (2, 12 + 5));
    assert!(node.last_cost.is_some());

    let pro = (Provider::DeepSeek, "deepseek-v4-pro");
    let (node, sent) = d.ask(pro, TUBE, "어디서 찍었나요?");
    assert_eq!(sent.len(), 1, "watched again");
    assert!(
        sent[0]
            .json()
            .to_string()
            .contains("[0:30] 토끼가 나옵니다.")
    );
    assert_eq!(node.last_usage.unwrap().calls, 1);
    // Another part of it is another thing to watch.
    let (_, sent) = d.ask(claude, &format!("{TUBE}?t=42"), "누가 나오나요?");
    assert_eq!(sent.len(), 2);

    let (node, sent) = d.ask(claude, TUBE, "");
    assert_eq!(sent.len(), 1);
    assert!(sent[0].path.contains("enerateContent"));
    assert_eq!(node.output, "[0:30] 토끼가 나옵니다.");
    assert_eq!(node.last_usage.unwrap().calls, 1);
}

/// With no key of Gemini's a YouTube video needs its transcript: the card says so before
/// anything is asked, and leads to the box. Then any AI answers from it, and with no question
/// the nodes after it get the transcript too.
#[test]
fn a_pasted_transcript_is_enough_for_any_ai() {
    let mut d = Desk::with_ais(&[Provider::Claude]);
    let claude = (Provider::Claude, "claude-haiku-5-5");
    let (node, sent) = d.ask(claude, TUBE, "누가 나오나요?");
    assert!(sent.is_empty());
    assert!(
        node.output.contains("Gemini 키를 설정하거나"),
        "{}",
        node.output
    );
    assert!(d.shows("Gemini 키나 대본이 있어야"));
    d.press("대본 넣기");
    assert!(d.app.results_open);
    let ctx = d.ctx.clone();
    let id = node.id;
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(egui::Id::unique(("video-script", "insp", id)))
    );
    let typed = vec![egui::Event::Text("0:12 토끼가 굴에서 나온다".into())];
    let _ = crate::theme::test_pass(&ctx, frame_input(screen_rect(), typed), |ctx| {
        d.app.update(ctx, &mut d.frame)
    });
    d.idle();
    assert_eq!(d.node(id).video.script, "0:12 토끼가 굴에서 나온다");
    assert!(d.shows("붙여 넣은 대본으로"));
    for (prompt, tail) in [("누가 나오나요?", false), ("", true)] {
        let before = d.web.requests().len();
        d.app.nodes.iter_mut().find(|n| n.id == id).unwrap().prompt = prompt.into();
        run_node_to_end(&mut d.app, id);
        let sent = d.web.requests().split_off(before);
        let asked = sent.iter().find(|r| r.path == "/v1/messages").unwrap();
        assert!(
            asked
                .json()
                .to_string()
                .contains("0:12 토끼가 굴에서 나온다")
        );
        let said = &d.node(id).output;
        assert!(said.starts_with("세 가지 까닭입니다."), "{said}");
        assert_eq!(
            said.ends_with("## 대본\n\n0:12 토끼가 굴에서 나온다"),
            tail,
            "{said}"
        );
    }
    // Another link: what was said in the last video is not said in this one.
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.video.forget();
    assert!(n.video.script.is_empty());
}

/// A video with no sound, one whose sound could not be taken down, and one asked about
/// beyond its end.
#[cfg(windows)]
#[test]
fn what_was_not_heard_is_said() {
    let mut d = Desk::with_ais(&[Provider::Claude, Provider::OpenAi]);
    let claude = (Provider::Claude, "claude-haiku-5-5");
    let (node, sent) = d.ask(claude, "{web}/silent.mp4", "무엇이 나오나요?");
    assert_eq!(sent.len(), 1, "no sound was sent to be heard");
    assert!(sent[0].json().to_string().contains("nobody speaks in it"));
    assert_eq!(node.output, "세 가지 까닭입니다.");

    let (node, sent) = d.ask(claude, "{web}/real.mp4", "");
    assert!(
        node.output.ends_with("## 말소리\n\n[0:00] 벌이 사라집니다"),
        "{}",
        node.output
    );
    assert_eq!(sent.len(), 2);

    let (node, sent) = d.ask(claude, "{web}/real.mp4#t=30", "무엇이 나오나요?");
    assert!(sent.is_empty());
    assert!(
        node.output
            .contains("영상이 끝난 뒤입니다 (영상 길이 0:02)"),
        "{}",
        node.output
    );

    let mut d = Desk::with_ais(&[Provider::Claude, Provider::OpenAi]);
    let openai = d
        .app
        .config
        .profiles
        .iter_mut()
        .find(|p| p.provider == Provider::OpenAi);
    openai.unwrap().saved_key = "bad".into();
    let (node, sent) = d.ask(claude, "{web}/real.mp4", "무엇이 나오나요?");
    assert!(
        node.output
            .starts_with("※ 말소리를 끝까지 받아 적지 못했습니다"),
        "{}",
        node.output
    );
    assert!(
        node.output.ends_with("세 가지 까닭입니다."),
        "{}",
        node.output
    );
    let said = sent.last().unwrap().json().to_string();
    assert!(said.contains("its sound was not heard") && scenes_in(&said).0 == 4);
}

/// The part that is looked at: its scenes, its sound, and times counted from the start of
/// the video.
#[cfg(windows)]
#[test]
fn a_part_of_a_file_keeps_the_videos_times() {
    let mut d = Desk::with_ais(&[Provider::Claude, Provider::OpenAi]);
    let url = format!("{}/real.mp4", d.web.base);
    let id = d.app.add_video_node(&url, None);
    d.told(id);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.prompt = "무엇이 나오나요?".into();
    (n.provider, n.model) = (Some(Provider::Claude), None);
    // An end after the video's own is its end.
    (n.video.start, n.video.end) = (Some(1), Some(90));
    run_node_to_end(&mut d.app, id);
    let sent = d.web.requests();
    let heard = sent
        .iter()
        .find(|r| r.path.ends_with("transcriptions"))
        .expect("heard");
    // One second of it: 16,000 samples of two bytes, and what goes around them.
    let size = heard.body.len();
    assert!((30_000..40_000).contains(&size), "{size}");
    let said = sent
        .iter()
        .rfind(|r| r.path == "/v1/messages")
        .unwrap()
        .json()
        .to_string();
    assert!(said.contains("[0:01] 벌이 사라집니다"), "{said}");
    assert!(
        said.contains("Scene 1 at 0:01:") && !said.contains("at 0:00:"),
        "{said}"
    );
}

/// "+ 분석" links a prompt after the video: another click another one, under the first. Run,
/// it has the video looked at first, and reads what was written of it.
#[test]
fn a_prompt_linked_after_a_video_asks_about_it() {
    let mut d = Desk::with_ais(&[Provider::Gemini, Provider::Claude]);
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    d.app.selected.clear();
    d.idle();
    d.press("+ 분석");
    let ask = d.app.nodes.last().unwrap().clone();
    assert_eq!(ask.inputs, [id]);
    assert_eq!(ask.title, "영상 분석");
    assert_eq!(ask.provider, None, "on the AI of the settings");
    assert!(ask.prompt.contains("## 핵심 요약"));
    assert!(ask.pos[0] > d.node(id).pos[0] + 100.0);
    let second = d.app.add_video_question(id).unwrap();
    assert!(d.node(second).pos[1] > ask.pos[1] + 50.0);
    assert_eq!(d.node(second).pos[0], ask.pos[0]);
    d.app.undo();
    assert_eq!(d.app.nodes.len(), 2, "one step");

    let n = d.app.nodes.iter_mut().find(|n| n.id == ask.id).unwrap();
    n.provider = Some(Provider::Claude);
    let before = d.web.requests().len();
    d.app.run_card(ask.id);
    d.finish();
    let sent = d.web.requests().split_off(before);
    let sent: Vec<_> = sent.iter().filter(|r| r.method == "POST").collect();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].path.contains("enerateContent"));
    assert!(
        sent[1]
            .json()
            .to_string()
            .contains("[0:30] 토끼가 나옵니다.")
    );
    assert_eq!(d.node(ask.id).output, "세 가지 까닭입니다.");
    // Looked at already: the question alone.
    let before = d.web.requests().len();
    d.app.run_card(ask.id);
    d.finish();
    let sent = d.web.paths().split_off(before);
    assert_eq!(sent, ["POST /v1/messages"]);
    // The same for the chosen nodes (F6).
    d.app.nodes.iter_mut().for_each(|n| n.output.clear());
    d.app.selected = [ask.id].into_iter().collect();
    let before = d.web.requests().len();
    d.app.run_selected();
    d.finish();
    let sent = d.web.requests().split_off(before);
    assert_eq!(sent.iter().filter(|r| r.method == "POST").count(), 2);
    assert_eq!(d.node(ask.id).output, "세 가지 까닭입니다.");
    // One that is off is not looked at: the question is asked of what there is.
    d.app.nodes.iter_mut().for_each(|n| n.output.clear());
    d.app.nodes.iter_mut().find(|n| n.id == id).unwrap().enabled = false;
    d.app.run_card(ask.id);
    d.finish();
    assert!(d.node(id).output.is_empty());
}

/// What a run is expected to take counts what is paid on the way: the watching for the node's
/// AI, and the hearing.
#[cfg(windows)]
#[test]
fn the_estimate_counts_who_helps() {
    let mut d = Desk::with_ais(&[Provider::Gemini, Provider::Claude, Provider::OpenAi]);
    let tube = d.app.add_video_node(TUBE, None);
    let file = d
        .app
        .add_video_node(&format!("{}/real.mp4", d.web.base), None);
    d.told(tube);
    d.told(file);
    for n in &mut d.app.nodes {
        n.prompt = "무엇이 나오나요?".into();
        (n.provider, n.model) = (Some(Provider::Claude), Some("claude-haiku-5-5".into()));
        n.video.seconds = Some(120);
    }
    let models = |app: &App, id: usize| -> Vec<(String, u64)> {
        let est = app.estimate_run(&[id]);
        est.nodes
            .iter()
            .map(|g| (g.model.clone(), g.input))
            .collect()
    };
    let told = models(&d.app, tube);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told.iter()
            .any(|(m, n)| m.starts_with("gemini") && *n == 12_000),
        "{told:?}"
    );
    let est = d.app.estimate_run(&[tube]);
    assert!(est.nodes.iter().all(|g| g.usd.is_some_and(|c| c > 0.0)));
    let told = models(&d.app, file);
    assert_eq!(told.len(), 2, "{told:?}");
    let own = told.iter().find(|(m, _)| m.starts_with("claude")).unwrap();
    // 32 scenes and two minutes of talk.
    assert!((16_000..18_000).contains(&own.1), "{told:?}");
    // Its transcript is there: nobody has to hear it.
    d.app
        .nodes
        .iter_mut()
        .for_each(|n| n.video.script = "토끼".into());
    assert_eq!(models(&d.app, file).len(), 1);
    assert_eq!(models(&d.app, tube).len(), 1);
}

/// The demo AI reads nothing, and the card says so.
#[test]
fn the_demo_ai_does_not_say_it_read_the_page() {
    let mut d = Desk::new();
    d.app.config.provider = Provider::Mock;
    let id = d.app.add_video_node(TUBE, None);
    d.app.nodes[0].provider = None;
    d.told(id);
    assert!(d.shows("데모 답입니다. AI를 연결하면"));
    assert!(!d.shows("페이지 글만"));
    let before = d.web.requests().len();
    run_node_to_end(&mut d.app, id);
    let said = &d.node(id).output;
    assert!(!said.is_empty() && !said.contains("[오류]"), "{said}");
    assert_eq!(d.web.requests().len(), before, "no site is asked for it");
}

/// With Gemini's key there, a node made while the settings name another AI is on Gemini.
#[test]
fn a_new_one_is_on_the_ai_that_watches() {
    let mut d = Desk::on_claude();
    let id = d.app.add_video_node(TUBE, None);
    assert_eq!(d.node(id).provider, Some(Provider::Gemini));
    d.told(id);
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    assert_eq!(d.node(id).provider, None, "the app's own is Gemini");
    d.told(id);
}

/// A node with no link does not run, and says what is missing.
#[test]
fn without_a_link_it_does_not_run() {
    let mut d = Desk::new();
    let id = d.app.add_video_node("", None);
    d.app.nodes[0].prompt = "요약".into();
    d.app.spawn_generate(id);
    assert!(!d.app.pending.contains_key(&id));
    assert!(
        d.app.status.contains("영상 링크가 없습니다"),
        "{}",
        d.app.status
    );
    // A link in the prompt does as well: a plan writes it there.
    d.app.nodes[0].prompt = format!("요약\n{TUBE}");
    run_node_to_end(&mut d.app, id);
    assert_eq!(d.node(id).output, "[0:30] 토끼가 나옵니다.");
}

/// ▶ opens the player's window with the video in it. It moves with the window, gives way to
/// a dialog, and ends with its window.
#[test]
fn a_video_plays_in_its_window() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    d.press("영상 보기: 큰 토끼 이야기");
    let done = told::done();
    assert!(
        done.len() == 1 && done[0].starts_with("open page "),
        "{done:?}"
    );
    let size: Vec<f32> = done[0]["open page ".len()..]
        .split('x')
        .map(|n| n.parse().unwrap())
        .collect();
    assert!(size[0] > 500.0 && size[1] > 300.0, "{size:?}");
    assert!(d.shows("브라우저에서 열기"));
    d.app.show_about = true;
    d.idle();
    assert_eq!(told::done(), ["hide"]);
    d.app.show_about = false;
    d.idle();
    assert_eq!(told::done(), ["show"]);
    // A press on the app takes the keyboard back from the video.
    let at = egui::pos2(500.0, 790.0);
    click_at(&mut d.app, &mut d.frame, &d.ctx, at);
    assert!(told::done().contains(&"keys back".to_string()));
    d.press("브라우저에서 열기");
    assert_eq!(
        crate::gui::opened_in_test(),
        ["https://www.youtube.com/watch?v=aqz-KE-bpKQ"]
    );
    assert!(d.app.videos.playing.is_none());
    assert_eq!(told::done().last().map(String::as_str), Some("close"));
}

/// Its window runs the node, and another document takes the video with it.
#[test]
fn the_players_window_runs_the_node_and_ends_with_the_document() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    d.app.video_act(id, Act::Play);
    d.idle();
    let at = d.app.videos.playing.is_some();
    assert!(at);
    told::done();
    let runs = all_widgets(&mut d.app, &mut d.frame, &d.ctx, |n| {
        n.label() == Some("▶ 실행")
    });
    let inside = d
        .ctx
        .memory(|m| m.area_rect(egui::Id::unique("player-window")))
        .unwrap();
    let run = runs
        .into_iter()
        .find(|p| inside.contains(*p))
        .expect("a run button");
    click_at(&mut d.app, &mut d.frame, &d.ctx, run);
    assert!(d.app.pending.contains_key(&id) || !d.node(id).output.is_empty());
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while d.app.pending.contains_key(&id) {
        assert!(std::time::Instant::now() < end, "the run never ended");
        std::thread::sleep(Duration::from_millis(10));
        d.app.poll_jobs();
    }
    assert_eq!(d.node(id).output, "[0:30] 토끼가 나옵니다.");
    d.app.reset_ui_memory = true;
    d.idle();
    assert!(d.app.videos.playing.is_none());
    assert_eq!(told::done().last().map(String::as_str), Some("close"));
}

/// Where the app cannot show it, the browser does, and the reason is said.
#[test]
fn a_player_that_does_not_open_leaves_it_to_the_browser() {
    let mut d = Desk::new();
    let id = d.app.add_video_node(TUBE, None);
    d.told(id);
    told::FAILS.set(Some("WebView2 없음".into()));
    d.app.video_act(id, Act::Play);
    d.idle();
    assert!(d.app.videos.playing.is_none());
    assert_eq!(crate::gui::opened_in_test().len(), 1);
    assert!(d.app.status.contains("WebView2 없음"), "{}", d.app.status);
}

/// What a file says of its video is read back; a file without one stays as it was.
#[test]
fn the_link_is_saved_with_the_canvas() {
    let mut d = Desk::new();
    d.app.add_node("글".into(), "p".into(), true);
    assert!(!d.app.snapshot().to_json().unwrap().contains("\"video\""));
    let id = d.app.add_video_node(&format!("{TUBE}?t=12"), None);
    d.told(id);
    let json = d.app.snapshot().to_json().unwrap();
    let back = crate::store::StoredDoc::from_json(&json).unwrap();
    assert_eq!(back.nodes[1].video, d.node(id).video);
    assert_eq!(back.nodes[1].video.start, Some(12));
}

/// Pictures of the card for a person to look at: `SYMPHONY_SHOTS=folder`.
#[test]
#[ignore = "writes pictures"]
fn shots_of_the_video_card() {
    let dir = std::path::PathBuf::from(std::env::var("SYMPHONY_SHOTS").expect("SYMPHONY_SHOTS"));
    let only = std::env::var("SYMPHONY_SHOT").ok();
    for (name, theme, lang) in [
        ("cards_dark_ko", crate::theme::Theme::Dark, Lang::Ko),
        ("cards_light_de", crate::theme::Theme::Light, Lang::De),
        ("player_dark_ko", crate::theme::Theme::Dark, Lang::Ko),
        ("editor_light_ko", crate::theme::Theme::Light, Lang::Ko),
        ("terms_dark_ko", crate::theme::Theme::Dark, Lang::Ko),
        ("terms_light_de", crate::theme::Theme::Light, Lang::De),
        ("notes_light_ko", crate::theme::Theme::Light, Lang::Ko),
        ("first_light_ko", crate::theme::Theme::Light, Lang::Ko),
        ("search_dark_ko", crate::theme::Theme::Dark, Lang::Ko),
        ("about_light_de", crate::theme::Theme::Light, Lang::De),
    ] {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let mut d = Desk::unseen();
        d.app.config.theme = theme;
        d.app.config.lang = lang;
        crate::theme::apply_meta_theme(&d.ctx, theme);
        crate::fonts::install(&d.ctx);
        let a = d
            .app
            .add_video_node("https://vimeo.com/76979871", Some([300.0, 30.0]));
        let b = d.app.add_video_node("", Some([300.0, 440.0]));
        let c = d.app.add_video_node(TUBE, Some([700.0, 30.0]));
        let ted = "https://www.ted.com/talks/someone_on_something";
        d.app.add_video_node(ted, Some([700.0, 560.0]));
        d.answered(a);
        d.answered(c);
        for n in &mut d.app.nodes {
            if n.id == a {
                n.provider = Some(Provider::Claude);
            }
            if n.id == c {
                n.set_view(crate::node::CardView::Whole);
                n.prompt = "핵심 주장과 근거를 시각과 함께 정리해 주세요".into();
                (n.video.start, n.video.end) = (Some(30), Some(90));
            }
        }
        d.app.selected = [if name.starts_with("editor") { c } else { b }]
            .into_iter()
            .collect();
        if name.starts_with("player") || name.starts_with("terms") {
            d.app.config.video_terms = name.starts_with("player");
            d.app.video_act(c, Act::Play);
        }
        if name.starts_with("notes") {
            (d.app.notices_open, d.app.notices_use) = (true, true);
        }
        d.app.show_about = name.starts_with("about");
        if name.starts_with("search") {
            d.app.show_settings = true;
            d.app.settings_tab = crate::state::SettingsTab::WebFiles;
            d.app.config.search_provider = crate::web::SearchProvider::Brave;
        }
        if name.starts_with("first") {
            d.app.nodes.clear();
            d.app.selected.clear();
            d.app.results_open = true;
            d.app.seed_sample_nodes();
        }
        if name.starts_with("editor") {
            d.app.results_open = true;
            d.app.results_tab = crate::rightpage::RightPage::Node;
        }
        d.app.status.clear();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 860.0));
        let Desk {
            ctx, app, frame, ..
        } = &mut d;
        let img = snap_shot(ctx, screen, 1.0, 14, |ctx| app.update(ctx, frame));
        img.save(dir.join(format!("video_{name}.png"))).unwrap();
    }
}

/// A plan's video node: the link it wrote in the prompt goes to the link box, and the node
/// is on the AI that watches. No site is asked before the person runs it; the run brings the
/// video's name to the card.
#[test]
fn a_plans_video_node_has_its_link_in_the_box() {
    let mut d = Desk::on_claude();
    let plan = crate::blueprint::parse_plan(&format!(
        r#"{{"title":"t","nodes":[{{"title":"영상 보기","mode":"web_video","prompt":"{TUBE}\n핵심만 정리"}}]}}"#
    ))
    .unwrap();
    d.app.apply_blueprint(plan);
    d.idle();
    let id = d.app.nodes[0].id;
    let n = d.node(id);
    assert_eq!(n.mode, NodeMode::WebVideo);
    assert_eq!(
        (n.video.url.as_str(), n.prompt.as_str()),
        (TUBE, "핵심만 정리")
    );
    assert_eq!(n.provider, Some(Provider::Gemini));
    assert!(d.web.requests().is_empty(), "{:?}", d.web.paths());
    run_node_to_end(&mut d.app, id);
    d.told(id);
    assert_eq!(d.node(id).video.title, "큰 토끼 이야기");
    assert_eq!(d.node(id).title, "영상 보기", "the plan's name stays");
}

/// The node page's button; its time limit holds a long video.
#[test]
fn the_node_page_adds_one_with_time_enough() {
    let mut d = Desk::new();
    d.app.menu_page = Some(crate::menupage::MenuPage::Node);
    d.idle();
    d.press("웹 영상 추가");
    let n = &d.app.nodes[0];
    assert_eq!(n.mode, NodeMode::WebVideo);
    assert_eq!(
        n.usual_time(Duration::from_secs(120)),
        Duration::from_secs(600)
    );
    assert_eq!(
        n.usual_time(Duration::from_secs(900)),
        Duration::from_secs(900)
    );
    let text = PromptNode::new(9, "n".into(), "p".into(), true, [0.0; 2]);
    assert_eq!(
        text.usual_time(Duration::from_secs(120)),
        Duration::from_secs(120)
    );
}

/// A link typed by hand is asked about once it stands, not at every letter of it.
#[test]
fn a_link_is_not_looked_up_letter_by_letter() {
    let mut d = Desk::new();
    let id = d.app.add_video_node("", None);
    d.idle();
    for part in ["https://vimeo.com/7", "6", "9", "7", "9", "8", "7", "1"] {
        let typed = vec![egui::Event::Text(part.into())];
        run_frame(&mut d.app, &mut d.frame, &d.ctx, typed);
    }
    assert_eq!(d.node(id).video.url, "https://vimeo.com/76979871");
    std::thread::sleep(Duration::from_millis(800));
    d.idle();
    d.told(id);
    assert_eq!(d.node(id).video.title, "바다");
    let paths = d.web.paths();
    let asked = paths.iter().filter(|p| p.contains("oembed")).count();
    assert_eq!(asked, 1, "{paths:?}");
}
